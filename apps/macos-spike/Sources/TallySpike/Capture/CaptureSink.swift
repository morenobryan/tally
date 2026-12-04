// Where captured lines go. A local mock: the real app would file through
// the backend (`TallyBackend`), but capture is outside the contract's scope.

import Foundation

@MainActor
protocol CaptureSink: AnyObject {
    /// Files one line. Throws a message to show inline when it refuses.
    func capture(_ title: String) throws
}

struct CaptureRejection: Error, CustomStringConvertible {
    var message: String
    var description: String { message }
}

/// Records captured lines in memory and logs them to stderr.
@MainActor
final class MockCaptureSink: CaptureSink {
    private(set) var lines: [String] = []

    func capture(_ title: String) throws {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            throw CaptureRejection(message: "A task needs a title.")
        }
        lines.append(title)
        CaptureLog.write("capture filed #\(lines.count): \(title.debugDescription)")
    }
}

enum CaptureLog {
    static func write(_ line: String) {
        FileHandle.standardError.write(Data("tally-spike \(line)\n".utf8))
    }
}
