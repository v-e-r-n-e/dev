import AppKit

enum Terminal {
  static let home = FileManager.default.homeDirectoryForCurrentUser
  static let dev = home.appendingPathComponent(".local/bin/dev").path
  static func command(_ args: [String]) -> String? {
    let p = Process()
    let pipe = Pipe()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/env")
    p.arguments = args
    p.standardOutput = pipe
    p.standardError = FileHandle.nullDevice
    p.standardInput = FileHandle.nullDevice
    do { try p.run() } catch { return nil }
    DispatchQueue.global().asyncAfter(deadline: .now() + 12) {
      if p.isRunning { p.terminate() }
    }
    let bytes = pipe.fileHandleForReading.readDataToEndOfFile()
    p.waitUntilExit()
    return p.terminationStatus == 0 ? String(decoding: bytes, as: UTF8.self) : nil
  }

  static func connect() async {
    _ = await Task.detached {
      command([home.appendingPathComponent(".local/libexec/dev-q").path, "status"])
    }.value
  }

  static func viewing() -> Set<String> {
    let dir = home.appendingPathComponent(".local/state/dev/viewing")
    let files =
      (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
    var ids = Set<String>()
    for path in files {
      guard let pid = Int32(path.lastPathComponent), pid > 1, kill(pid, 0) == 0,
        let id = try? String(contentsOf: path, encoding: .utf8), Question.valid(id)
      else { continue }
      ids.insert(id)
    }
    return ids
  }

  enum App: String, CaseIterable {
    case iterm = "com.googlecode.iterm2"
    case terminal = "com.apple.Terminal"
    case ghostty = "com.mitchellh.ghostty"
    case alacritty = "org.alacritty"
    case wezterm = "com.github.wez.wezterm"
    case kitty = "net.kovidgoyal.kitty"

    var name: String {
      switch self {
      case .iterm: return "iTerm2"
      case .terminal: return "Terminal"
      case .ghostty: return "Ghostty"
      case .alacritty: return "Alacritty"
      case .wezterm: return "WezTerm"
      case .kitty: return "kitty"
      }
    }

    static var installed: [App] {
      allCases.filter {
        NSWorkspace.shared.urlForApplication(withBundleIdentifier: $0.rawValue) != nil
      }
    }

    // Only examine the tmux client's parent chain. The short BSD record works
    // across login(1) without looking at arguments or environment variables.
    static func owner(_ client: pid_t) -> App? {
      var pid = client
      let size = Int32(MemoryLayout<proc_bsdshortinfo>.size)
      for _ in 0..<16 {
        guard pid > 1 else { break }
        if let id = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier,
          let app = App(rawValue: id)
        {
          return app
        }
        var info = proc_bsdshortinfo()
        guard proc_pidinfo(pid, PROC_PIDT_SHORTBSDINFO, 0, &info, size) == size else { break }
        pid = pid_t(info.pbsi_ppid)
      }
      return nil
    }

    func launch(question: String?) -> Bool {
      let open = ["/usr/bin/open", "-b", rawValue]
      switch self {
      case .terminal, .iterm:
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(
          "Dev-\(UUID().uuidString).command")
        // Only a validated question ID can enter this self-removing launcher.
        let id = question ?? ""
        guard id.isEmpty || Question.valid(id) else { return false }
        let line =
          "#!/bin/sh\n/bin/rm -f -- \"$0\"\nexport DEV_INBOX_WINDOW=1\nexec \"$HOME/.local/bin/dev\" questions \(id)\n"
        guard
          FileManager.default.createFile(
            atPath: file.path, contents: Data(line.utf8),
            attributes: [.posixPermissions: 0o700])
        else { return false }
        if command(open + [file.path]) != nil { return true }
        try? FileManager.default.removeItem(at: file)
        return false
      default:
        let args = [dev, "questions"] + (question.map { [$0] } ?? [])
        let flags: [String]
        switch self {
        case .wezterm: flags = ["start", "--"]
        case .kitty: flags = []
        default: flags = ["-e"]
        }
        return command(
          open + ["-n", "--args"] + flags + ["/usr/bin/env", "DEV_INBOX_WINDOW=1"] + args) != nil
      }
    }
  }

  struct Client {
    let session: String
    let activity: Int
    let pid: pid_t
    let tty: String
    let app: App?
    let server: [String]

    // Never use an inherited ITERM_SESSION_ID from the tmux server. It can
    // belong to an older window. Address the actual attached terminal instead.
    func revealITerm() -> Bool {
      guard app == .iterm, tty.range(of: #"^/dev/ttys[0-9]+\z"#, options: .regularExpression) != nil
      else { return false }
      let fd = Darwin.open(tty, O_WRONLY | O_NOCTTY | O_NOFOLLOW | O_NONBLOCK)
      guard fd >= 0 else { return false }
      defer { Darwin.close(fd) }
      var st = stat()
      var info = proc_bsdinfo()
      let size = Int32(MemoryLayout<proc_bsdinfo>.size)
      guard fstat(fd, &st) == 0, st.st_uid == getuid(), isatty(fd) == 1,
        proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size,
        info.e_tdev == UInt32(bitPattern: st.st_rdev), info.pbi_uid == getuid(),
        info.e_tpgid == info.pbi_pgid, App.owner(pid) == .iterm
      else { return false }
      // iTerm's OSC 1337 control sequence is display output, never shell input.
      let focus = "\u{1b}]1337;StealFocus\u{7}"
      return focus.withCString { Darwin.write(fd, $0, focus.utf8.count) == focus.utf8.count }
    }

    func raise() -> Bool {
      guard let app else { return false }
      if app == .iterm && revealITerm() {
        // Give iTerm a moment to select the session. LaunchServices can still
        // unhide the app if terminal focus requests are disabled.
        Thread.sleep(forTimeInterval: 0.08)
      }
      if NSWorkspace.shared.frontmostApplication?.bundleIdentifier == app.rawValue { return true }
      return command(["/usr/bin/open", "-b", app.rawValue]) != nil
    }
  }

  static func clients(
    _ server: [String], panes: String, attached: String,
    owner: (pid_t) -> App? = App.owner
  ) -> [Client] {
    let sessions = Set(
      panes.split(separator: "\n").compactMap { line -> String? in
        let fields = line.split(separator: " ")
        guard fields.count == 2, UInt16(fields[1]) != nil else { return nil }
        return String(fields[0])
      })
    return attached.split(separator: "\n").compactMap { line -> Client? in
      let fields = line.split(separator: " ")
      guard fields.count == 4, let time = Int(fields[0]), sessions.contains(String(fields[1])),
        let pid = pid_t(fields[2]), pid > 1, fields[3].hasPrefix("/dev/tty")
      else { return nil }
      return Client(
        session: String(fields[1]), activity: time, pid: pid, tty: String(fields[3]),
        app: owner(pid), server: server)
    }
  }

  static func choose(_ clients: [Client], preferred: App?) -> Client? {
    clients.filter { preferred == nil || $0.app == preferred }.max { $0.activity < $1.activity }
  }

  // In addition to the default server, standalone Dev creates disposable
  // dev-desk-PID sockets. Ignore stale sockets after their client exits.
  static func attachedClients() -> [Client] {
    var servers = [["tmux"]]
    let base = ProcessInfo.processInfo.environment["TMUX_TMPDIR"] ?? "/tmp"
    let dir = "\(base)/tmux-\(getuid())"
    for name in (try? FileManager.default.contentsOfDirectory(atPath: dir)) ?? [] {
      guard name.hasPrefix("dev-desk-"), let pid = pid_t(name.dropFirst("dev-desk-".count)),
        pid > 1, kill(pid, 0) == 0
      else { continue }
      servers.append(["tmux", "-L", name])
    }
    return servers.flatMap { server -> [Client] in
      guard let panes = command(server + ["list-panes", "-a", "-F", "#{session_id} #{@dev-port}"]),
        let attached = command(
          server + [
            "list-clients", "-F", "#{client_activity} #{session_id} #{client_pid} #{client_tty}",
          ])
      else { return [] }
      return clients(server, panes: panes, attached: attached)
    }
  }

  static func present(_ id: String?, preferred: App?) -> Bool {
    guard id.map(Question.valid) ?? true else { return false }
    let args = [dev, "questions"] + (id.map { [$0] } ?? [])
    if let client = choose(attachedClients(), preferred: preferred),
      command(
        client.server + [
          "new-window", "-t", client.session + ":", "-e", "DEV_INITIAL_PICKER=1",
          "-e", "DEV_INBOX_WINDOW=1", "-n", "Inbox",
        ] + args) != nil
    {
      return client.app == nil || client.raise()
    }
    return (preferred ?? .terminal).launch(question: id)
  }
}

// All status changes are serialized. Only a numeric count crosses SSH.
final class Badges {
  private let jobs = DispatchQueue(label: "Dev.badge", qos: .utility)
  private var last: Int?
  private var retryClear = false
  private var published = Date.distantPast
  private static func host(_ key: String) -> String? {
    let file = Terminal.home.appendingPathComponent(".config/dev/" + key)
    guard let raw = try? String(contentsOf: file, encoding: .utf8) else { return nil }
    let host = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    return host.range(of: "^[A-Za-z0-9_][A-Za-z0-9_.@-]*\\z", options: .regularExpression) == nil
      ? nil : host
  }
  static func commands(socket: String, count: Int, pulse: Bool) -> [String] {
    let base = ["tmux", "-L", socket]
    var args =
      base + [
        "set-option", "-gq", "@dev-questions", String(count), ";",
        "set-option", "-gq", "@dev-pulse", pulse ? "1" : "0",
      ]
    if pulse {
      args += [
        ";", "run-shell", "-b", "-d", "1.3", "tmux -L \(socket) set-option -gq @dev-pulse 0",
      ]
    }
    return args
  }
  func update(_ count: Int, pulse: Bool) {
    jobs.async { [self] in
      guard
        last != count || pulse || retryClear
          || (count > 0 && Date().timeIntervalSince(published) > 120)
      else { return }
      last = count
      published = Date()
      retryClear = false
      _ = Terminal.command(Self.commands(socket: "dev-local", count: count, pulse: pulse))
      guard let host = Self.host("question-host"), host == Self.host("host") else { return }
      let remote = Self.commands(socket: "dev", count: count, pulse: pulse)
        .map { "'" + $0 + "'" }.joined(separator: " ")
      let result = Terminal.command([
        "/usr/bin/ssh", "-T", "-o", "ConnectTimeout=4",
        "-o", "BatchMode=yes", "-o", "ForwardAgent=no", "-o", "StrictHostKeyChecking=yes",
        "-o", "ServerAliveInterval=4", "-o", "ServerAliveCountMax=1", host, remote,
      ])
      // A dropped connection while clearing the final question must not
      // strand a badge on the hub until another question is asked.
      retryClear = count == 0 && result == nil
    }
  }
}
