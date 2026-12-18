import AppKit
import UserNotifications

@main
struct DevInbox {
  @MainActor static func main() {
    let app = NSApplication.shared
    let delegate = Inbox()
    app.setActivationPolicy(.accessory)
    app.delegate = delegate
    withExtendedLifetime(delegate) { app.run() }
  }
}

@MainActor
final class Inbox: NSObject, NSApplicationDelegate, NSMenuDelegate, UNUserNotificationCenterDelegate
{
  private let icon = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
  private let center = UNUserNotificationCenter.current()
  private let queue = Queue()
  private let badges = Badges()
  private let menu = NSMenu()
  private let prefs = UserDefaults.standard
  private var changes = Changes()
  private var questions = [Question]()
  private var stream: Task<Void, Never>?
  private var connected = false
  private var authorized = false
  private var problem: String?
  private var revision = 0
  private var previews: Bool { !prefs.bool(forKey: "hidePreviews") }
  private var sound: Bool { prefs.bool(forKey: "sound") }
  private var banners: Bool { !prefs.bool(forKey: "pause") }
  private var pendingRequests = Set<String>()

  func applicationDidFinishLaunching(_ notification: Notification) {
    center.delegate = self
    menu.delegate = self
    icon.menu = menu
    icon.button?.imagePosition = .imageLeading
    changes.previous = prefs.stringArray(forKey: "known").map(Set.init)
    updateIcon()
    restart()
    Task { await permission(request: true) }
    NSWorkspace.shared.notificationCenter.addObserver(
      self, selector: #selector(woke),
      name: NSWorkspace.didWakeNotification, object: nil)
  }
  @objc private func woke() { restart() }
  private func permission(request: Bool = false) async {
    let settings = await center.notificationSettings()
    if request && settings.authorizationStatus == .notDetermined {
      authorized = (try? await center.requestAuthorization(options: [.alert, .sound])) == true
    } else {
      authorized =
        settings.authorizationStatus == .authorized || settings.authorizationStatus == .provisional
    }
    prefs.set(authorized, forKey: "notificationAccess")
  }
  private func restart() {
    stream?.cancel()
    stream = Task {
      var pause: UInt64 = 1
      while !Task.isCancelled {
        do {
          await queue.reset()
          await Terminal.connect()
          try Task.checkCancellation()
          let events = try await queue.events()
          defer { events.task.cancel() }
          var checked = Date.distantPast
          for try await line in events.lines {
            try Task.checkCancellation()
            if line == "event: change" || Date().timeIntervalSince(checked) > 90 {
              try await refresh()
              checked = Date()
              pause = 1
            }
          }
          throw QueueError.offline
        } catch {
          if Task.isCancelled { return }
          connected = false
          updateIcon()
          try? await Task.sleep(nanoseconds: pause * 1_000_000_000)
          pause = min(pause * 2, 60)
        }
      }
    }
  }
  private func refresh() async throws {
    revision += 1
    let ticket = revision
    let snapshot = try await queue.list()
    try Task.checkCancellation()
    guard revision == ticket else { return }
    connected = true
    let viewed = Terminal.viewing()
    let fresh = changes.update(snapshot, viewing: viewed)
    let rows = snapshot.filter(\.open)
    questions = rows
    let active = Set(rows.map(\.key))
    let expired = pendingRequests.subtracting(active)
    if !expired.isEmpty { remove(expired) }
    pendingRequests = active
    updateIcon()
    badges.update(rows.count, pulse: !fresh.isEmpty)
    categories()
    if let known = changes.previous { prefs.set(known.sorted(), forKey: "known") }
    // Only retain fingerprints across restarts. Clear stale delivered alerts
    // even if the question closed while the Mac was asleep.
    Task {
      let delivered = await center.deliveredNotifications()
      let stale = delivered.filter { !pendingRequests.contains($0.request.identifier) }.map {
        $0.request.identifier
      }
      center.removeDeliveredNotifications(withIdentifiers: stale)
    }
    for q in fresh where banners {
      let key = q.key
      // Coalesce the initial stream snapshot and allow an already-open
      // reader to claim the question before macOS presents a banner.
      Task {
        try? await Task.sleep(nanoseconds: 450_000_000)
        await permission()
        guard authorized, pendingRequests.contains(key), !Terminal.viewing().contains(q.id), banners
        else { return }
        await notify(q)
      }
    }
  }
  private func remove(_ ids: Set<String>) {
    center.removePendingNotificationRequests(withIdentifiers: Array(ids))
    center.removeDeliveredNotifications(withIdentifiers: Array(ids))
  }
  private func categories() {
    var groups = Set<UNNotificationCategory>()
    for q in questions {
      var buttons = [UNNotificationAction]()
      if previews {
        for (n, choice) in q.quick.enumerated() {
          buttons.append(
            UNNotificationAction(
              identifier: "option\(n)", title: choice, options: [.authenticationRequired]))
        }
        if q.options?.isEmpty != false {
          buttons.append(
            UNTextInputNotificationAction(
              identifier: "reply", title: "Reply", options: [.authenticationRequired],
              textInputButtonTitle: "Send", textInputPlaceholder: "Your answer"))
        }
      }
      buttons.append(
        UNNotificationAction(
          identifier: "open", title: "Open in Dev", options: [.foreground, .authenticationRequired])
      )
      groups.insert(
        UNNotificationCategory(
          identifier: q.key, actions: buttons, intentIdentifiers: [], options: []))
    }
    center.setNotificationCategories(groups)
  }
  private func notify(_ q: Question) async {
    let c = UNMutableNotificationContent()
    let title = q.blocking == true ? "Waiting on you" : "New question"
    c.title = previews ? "\(title) · \(q.sender)" : title
    c.body = previews ? q.headline : "Open Dev to review this decision."
    c.userInfo = ["id": q.id]
    c.categoryIdentifier = q.key
    c.threadIdentifier = "dev-questions"
    c.interruptionLevel = .active
    if sound { c.sound = UNNotificationSound(named: UNNotificationSoundName("Quiet.aiff")) }
    let request = UNNotificationRequest(identifier: q.key, content: c, trigger: nil)
    do {
      try await center.add(request)
      if !pendingRequests.contains(q.key) || !banners { remove([q.key]) }
    } catch {
      problem = "Could not deliver a notification"
      updateIcon()
    }
  }
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
    withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    completionHandler([.banner, .list, .sound])
  }
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    let request = response.notification.request
    let id = request.content.userInfo["id"] as? String
    let action = response.actionIdentifier
    let text = (response as? UNTextInputNotificationResponse)?.userText
    Task { @MainActor in
      defer { completionHandler() }
      guard let id, Question.valid(id) else { return }
      let reply: Queue.Reply
      switch action {
      case UNNotificationDefaultActionIdentifier, "open":
        open(id)
        return
      case "option0": reply = .choice(0)
      case "option1": reply = .choice(1)
      case "reply":
        guard let text else { return }
        reply = .text(text)
      default: return
      }
      do {
        try await queue.answer(id: id, key: request.identifier, reply: reply)
        problem = nil
        try await refresh()
      } catch {
        problem = "Reply unconfirmed · check Inbox"
        updateIcon()
        restart()
      }
    }
  }
  private var preferredTerminal: Terminal.App? {
    guard let raw = prefs.string(forKey: "terminal") else { return nil }
    return Terminal.App(rawValue: raw)
  }
  private func open(_ id: String?) {
    let preferred = preferredTerminal
    Task {
      let success = await Task.detached { Terminal.present(id, preferred: preferred) }.value
      problem = success ? nil : "Could not open Dev"
      updateIcon()
    }
  }
  private func updateIcon() {
    let n = questions.count
    let label = connected ? "\(n) open question\(n == 1 ? "" : "s")" : "Reconnecting to Dev"
    let symbol =
      !connected || problem != nil
      ? "exclamationmark.bubble"
      : questions.contains(where: { $0.blocking == true })
        ? "questionmark.bubble.fill" : "questionmark.bubble"
    icon.button?.image = NSImage(systemSymbolName: symbol, accessibilityDescription: "Dev Inbox")
    icon.button?.title = n > 0 ? " \(n)" : ""
    icon.button?.toolTip = problem ?? label
    prefs.set(connected, forKey: "connected")
    prefs.set(n, forKey: "outstanding")
  }
  private func item(_ name: String, _ action: Selector? = nil, checked: Bool = false) -> NSMenuItem
  {
    let row = NSMenuItem(title: name, action: action, keyEquivalent: "")
    row.target = self
    row.state = checked ? .on : .off
    menu.addItem(row)
    return row
  }
  func menuNeedsUpdate(_ menu: NSMenu) {
    menu.removeAllItems()
    _ = item(problem ?? (connected ? "Dev Inbox" : "Dev Inbox · reconnecting…"))
    _ = item("Open Inbox", #selector(showInbox))
    menu.addItem(.separator())
    if questions.isEmpty { _ = item(connected ? "All caught up" : "Waiting for the queue…") }
    for q in questions {
      let mark = q.blocking == true ? "●" : "○"
      let row = item(
        "\(mark)  \(q.sender)  —  \(String(q.headline.prefix(62)))", #selector(selectQuestion(_:)))
      row.representedObject = q.id
      row.toolTip = q.headline
    }
    menu.addItem(.separator())
    let submenu = NSMenu(title: "Open In")
    let selected = preferredTerminal
    var choices = Terminal.App.installed
    if let selected, !choices.contains(selected) { choices.append(selected) }
    for choice in [nil] + choices.map(Optional.some) {
      let entry = NSMenuItem(
        title: choice?.name ?? "Automatic", action: #selector(chooseTerminal(_:)), keyEquivalent: ""
      )
      entry.target = self
      entry.representedObject = choice?.rawValue
      entry.state = choice == selected ? .on : .off
      submenu.addItem(entry)
      if choice == nil { submenu.addItem(.separator()) }
    }
    item("Open In").submenu = submenu
    _ = item("Notifications", #selector(toggleBanners), checked: banners)
    _ = item("Show question previews", #selector(togglePreview), checked: previews)
    _ = item("Quiet chime", #selector(toggleSound), checked: sound)
    _ = item(
      authorized ? "Notification settings…" : "Allow notifications in Settings…",
      #selector(settings))
    _ = item("Reconnect", #selector(reconnect))
    _ = item("Quit Dev Inbox", #selector(quit))
    Task { await permission() }
  }
  @objc private func chooseTerminal(_ sender: NSMenuItem) {
    prefs.set(sender.representedObject as? String, forKey: "terminal")
  }
  @objc private func showInbox() { open(nil) }
  @objc private func selectQuestion(_ sender: NSMenuItem) {
    open(sender.representedObject as? String)
  }
  @objc private func toggleSound() { prefs.set(!sound, forKey: "sound") }
  @objc private func toggleBanners() {
    prefs.set(banners, forKey: "pause")
    if !banners { remove(pendingRequests) }
  }
  @objc private func togglePreview() {
    prefs.set(previews, forKey: "hidePreviews")
    remove(pendingRequests)
    categories()
  }
  @objc private func settings() {
    NSWorkspace.shared.open(
      URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension")!)
  }
  @objc private func reconnect() { restart() }
  @objc private func quit() { NSApp.terminate(nil) }
}
