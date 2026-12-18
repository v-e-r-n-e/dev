import CryptoKit
import Foundation

struct Question: Decodable {
  let id: String
  let question: String
  let asked: String?
  let from: String?
  let topic: String?
  let context: String?
  let recommend: String?
  let options: [String]?
  let blocking: Bool?
  let status: String
  let pending: Pending?
  struct Pending: Decodable {}

  static func valid(_ id: String) -> Bool {
    id.range(of: "^[a-z0-9][a-z0-9-]{1,90}\\z", options: .regularExpression) != nil
  }
  var open: Bool { Self.valid(id) && status == "open" && pending == nil }
  var key: String {
    // Bind buttons to the exact decision, including the order of the options.
    let fields =
      [
        id, asked ?? "", from ?? "", topic ?? "", question, context ?? "",
        recommend ?? "", blocking == true ? "1" : "0",
      ] + (options ?? [])
    let hash = SHA256.hash(data: try! JSONEncoder().encode(fields))
    return hash.map { String(format: "%02x", $0) }.joined()
  }
  var headline: String {
    let raw = question.replacingOccurrences(of: "**", with: "").replacingOccurrences(
      of: "\u{60}", with: "")
    return String(Self.clean(raw).prefix(160))
  }
  var sender: String {
    let name = String((from ?? "").split(separator: "/").first ?? "Agent")
    let label =
      ["codex": "Codex", "claude": "Claude", "pi": "Pi", "opencode": "OpenCode"][name.lowercased()]
      ?? name
    return [label, topic ?? ""].map(Self.clean).filter { !$0.isEmpty }.joined(separator: " · ")
  }
  static func clean(_ s: String) -> String {
    String(s.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) || $0 == "\n" })
      .split(whereSeparator: \.isWhitespace).joined(separator: " ")
  }
  // Ambiguous, long, or context-dependent decisions go to the full reader.
  var quick: [String] {
    guard let options, options.count == 2,
      options.allSatisfy({ !$0.isEmpty && $0.count <= 25 && Self.clean($0) == $0 }),
      options[0].lowercased() != options[1].lowercased(), question.count <= 160
    else { return [] }
    return options
  }
}

struct Changes {
  var previous: Set<String>?
  mutating func update(_ open: [Question], viewing: Set<String>) -> [Question] {
    let keys = Set(open.map(\.key))
    defer { previous = keys }
    guard let previous else { return [] }  // Announce only arrivals, not the initial backlog.
    var sent = Set<String>()
    return open.filter {
      $0.open && !previous.contains($0.key) && !viewing.contains($0.id)
        && sent.insert($0.id).inserted
    }
  }
}

enum QueueError: Error { case invalid, changed, offline }
private final class LoopbackOnly: NSObject, URLSessionTaskDelegate {
  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) {
    completionHandler(nil)
  }
}

actor Queue {
  private let origin: String
  private let session: URLSession
  private var credential: String?
  init(port: UInt16 = 8899) {
    origin = "http://127.0.0.1:\(port)"
    let c = URLSessionConfiguration.ephemeral
    c.connectionProxyDictionary = ["HTTPEnable": false, "HTTPSEnable": false, "SOCKSEnable": false]
    c.httpShouldSetCookies = false
    c.urlCache = nil
    c.timeoutIntervalForRequest = 40
    session = URLSession(configuration: c, delegate: LoopbackOnly(), delegateQueue: nil)
  }
  func reset() { credential = nil }
  private func request(_ path: String, body: [String: String]? = nil) async throws -> Data {
    var r = URLRequest(url: URL(string: origin + path)!, timeoutInterval: 6)
    if path != "/" {
      if credential == nil {
        let page = String(decoding: try await request("/"), as: UTF8.self)
        guard
          let match = page.range(
            of: #"'X-Questions-Token':\s*'[A-Za-z0-9_-]{1,256}'"#, options: .regularExpression)
        else { throw QueueError.invalid }
        credential = page[match].split(separator: "'").last.map(String.init)
      }
      r.setValue(credential, forHTTPHeaderField: "X-Questions-Token")
      r.setValue(origin, forHTTPHeaderField: "Origin")
    }
    if let body {
      r.httpMethod = "POST"
      r.httpBody = try JSONEncoder().encode(body)
      r.setValue("application/json", forHTTPHeaderField: "Content-Type")
    }
    let (data, response) = try await session.data(for: r)
    guard let h = response as? HTTPURLResponse, (200...299).contains(h.statusCode),
      data.count <= 16 * 1024 * 1024
    else { throw QueueError.invalid }
    return data
  }
  func list() async throws -> [Question] {
    struct Listing: Decodable { let questions: [Question] }
    let data = try await request("/api/questions?status=open&limit=500")
    let rows = try JSONDecoder().decode(Listing.self, from: data).questions
    var ids = Set<String>()
    return rows.filter {
      $0.status == "open" && Question.valid($0.id) && ids.insert($0.id).inserted
    }
    .sorted {
      ($0.blocking == true ? 0 : 1, $0.asked ?? "") < ($1.blocking == true ? 0 : 1, $1.asked ?? "")
    }
  }
  enum Reply {
    case choice(Int)
    case text(String)
  }
  // Called only from a user notification response. A stale button cannot
  // silently answer a different question or override a pending reply.
  func answer(id: String, key: String, reply: Reply) async throws {
    guard Question.valid(id) else { throw QueueError.invalid }
    let path = "/api/questions/" + id
    let fresh = try JSONDecoder().decode(Question.self, from: try await request(path))
    guard fresh.open, fresh.id == id, fresh.key == key else { throw QueueError.changed }
    var payload = ["answer": ""]
    switch reply {
    case .choice(let index):
      guard fresh.quick.indices.contains(index) else { throw QueueError.changed }
      payload["chosen"] = fresh.quick[index]
    case .text(let note):
      guard !note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, note.count <= 8000 else {
        throw QueueError.invalid
      }
      payload["answer"] = note
    }
    _ = try await request(path + "/answer", body: payload)
  }
  func events() async throws -> URLSession.AsyncBytes {
    var r = URLRequest(url: URL(string: origin + "/api/events")!, timeoutInterval: 42)
    r.setValue("text/event-stream", forHTTPHeaderField: "Accept")
    let (bytes, res) = try await session.bytes(for: r)
    guard (res as? HTTPURLResponse)?.statusCode == 200, res.mimeType == "text/event-stream" else {
      throw QueueError.offline
    }
    return bytes
  }
}
