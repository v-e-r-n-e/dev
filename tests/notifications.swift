import Foundation

@main
struct TestNotifications {
  static func main() async throws {
    let clients = Terminal.clients(
      ["tmux"], panes: "$1 32001\n$2 32002\n$3 \n$4 12001",
      attached:
        "9 $1 11 /dev/ttys001\n12 $2 22 /dev/ttys002\n14 $3 33 /dev/ttys003\n15 $4 44 unsafe\n11 $1 55 /dev/ttys004",
      owner: { $0 == 22 ? .terminal : .iterm })
    precondition(clients.count == 3)
    precondition(Terminal.choose(clients, preferred: nil)?.pid == 22)
    precondition(Terminal.choose(clients, preferred: .iterm)?.tty == "/dev/ttys004")
    precondition(Terminal.choose(clients, preferred: .kitty) == nil)
    precondition(!Terminal.present("../invalid", preferred: .iterm))
    let queue = Queue(port: UInt16(CommandLine.arguments[1])!)
    let snapshot = try await queue.list()
    let rows = snapshot.filter(\.open)
    precondition(snapshot.count == 3 && rows.count == 2)
    let q = rows[0]
    precondition(q.id == "q1" && q.sender == "Codex · layout")
    precondition(q.headline == "Which layout?" && q.quick == ["Roomy", "Dense"])
    precondition(!Question.valid("id\n") && !Question.valid("-h") && !Question.valid("abc;sh"))
    precondition(rows[1].quick.isEmpty)
    var changes = Changes()
    precondition(changes.update(snapshot, viewing: []).isEmpty)
    precondition(changes.update([], viewing: []).isEmpty)
    let arrivals = changes.update(snapshot + rows, viewing: ["q2"])
    precondition(arrivals.map(\.id) == ["q1"])
    precondition(changes.update(snapshot, viewing: []).isEmpty)
    var restarted = Changes(previous: changes.previous)
    precondition(restarted.update(snapshot, viewing: []).isEmpty)
    let events = try await queue.events()
    var changed = false
    for try await line in events.lines {
      if line == "event: change" {
        changed = true
        break
      }
    }
    precondition(changed)
    do {
      try await queue.answer(id: q.id, key: "stale", reply: .choice(0))
      fatalError("stale action submitted")
    } catch QueueError.changed {}
    do {
      try await queue.answer(id: q.id, key: q.key, reply: .choice(2))
      fatalError("nonexistent option accepted")
    } catch QueueError.changed {}
    do {
      try await queue.answer(id: "q3", key: snapshot[2].key, reply: .text("already pending"))
      fatalError("duplicate answer")
    } catch QueueError.changed {}
    try await queue.answer(id: q.id, key: q.key, reply: .choice(1))
    try await queue.answer(id: "q2", key: rows[1].key, reply: .text("Ship it"))
    let pulse = Badges.commands(socket: "dev-local", count: 2, pulse: true)
    precondition(pulse.contains("2") && pulse.contains("run-shell"))
    precondition(!Badges.commands(socket: "dev", count: 0, pulse: false).contains("run-shell"))
  }
}
