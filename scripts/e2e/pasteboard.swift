// Retain the original pasteboard in memory only. On EOF (also when the test
// fails), put it back if the last write is still ours.
import AppKit

let board = NSPasteboard.general
let first = board.changeCount
let saved = (board.pasteboardItems ?? []).map { item in
    let copy = NSPasteboardItem()
    for type in item.types {
        guard let data = item.data(forType: type), copy.setData(data, forType: type) else {
            fatalError("Could not preserve a pasteboard format")
        }
    }
    return copy
}
var last = first
func report(_ message: String) {
    print(message)
    fflush(stdout)
}
func verify() {
    defer {
        if last != first && board.changeCount == last {
            board.clearContents()
            if !saved.isEmpty {
                precondition(board.writeObjects(saved))
            }
        }
    }
    while let line = readLine() {
        guard let expected = try? JSONDecoder().decode(String.self, from: Data(line.utf8)) else { return }
        guard board.changeCount == last else { return }
        report("ready")
        let limit = Date().addingTimeInterval(60)
        while board.changeCount == last && Date() < limit {
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        }
        let copied = board.changeCount
        guard copied != last, board.string(forType: .string) == expected,
              board.changeCount == copied else { return }
        last = copied
        report("copied")
    }
}
verify()
