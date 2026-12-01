import Foundation

#if os(macOS)
/// Where MoneyMoney keeps its database on disk (#779). Normal users do not find the sandbox container
/// by browsing, so the import panel opens there directly.
enum MoneyMoneyLocations {
    /// Data folder of the sandboxed App Store build, relative to the home directory. It holds the
    /// database and the statement PDFs, so one pick brings both along.
    static let relativeDataFolder =
        "Library/Containers/com.moneymoney-app.retail/Data/Library/Application Support/MoneyMoney"

    /// MoneyMoney's data folder if it exists, otherwise the home directory.
    static func importDirectory(
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        fileManager: FileManager = .default
    ) -> URL {
        let url = home.appendingPathComponent(relativeDataFolder, isDirectory: true)
        var isDirectory: ObjCBool = false
        if fileManager.fileExists(atPath: url.path, isDirectory: &isDirectory), isDirectory.boolValue {
            return url
        }
        return home
    }

    /// Finds MoneyMoney's `Statements` PDF folder automatically near the picked database
    /// (e.g. `../Statements` next to `Database/MoneyMoney.sqlite`) or inside the standard
    /// MoneyMoney data folder, so users never have to hunt for the sandbox container.
    static func autoStatementsDirectory(
        near databaseURL: URL?,
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        fileManager: FileManager = .default
    ) -> URL? {
        var candidates: [URL] = []
        if let db = databaseURL {
            let dir = db.hasDirectoryPath ? db : db.deletingLastPathComponent()
            candidates.append(dir.appendingPathComponent("Statements", isDirectory: true))
            candidates.append(dir.deletingLastPathComponent().appendingPathComponent("Statements", isDirectory: true))
        }
        let standard = home.appendingPathComponent(relativeDataFolder, isDirectory: true)
        candidates.append(standard.appendingPathComponent("Statements", isDirectory: true))
        for url in candidates {
            var isDir: ObjCBool = false
            if fileManager.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue {
                return url
            }
        }
        return nil
    }

    /// Starting directory for the manual statements folder picker.
    static func statementsPickerDirectory(
        near databaseURL: URL?,
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        fileManager: FileManager = .default
    ) -> URL {
        autoStatementsDirectory(near: databaseURL, home: home, fileManager: fileManager)
            ?? importDirectory(home: home, fileManager: fileManager)
    }
}

/// Looks on this Mac for statement PDFs missing from the statements folder (#2260): one Spotlight
/// query for every PDF, matched by file name here; the files found go to the import as
/// `extraStatementFiles` (the core checks each one's checksum).
enum MoneyMoneyStatementSearch {
    struct Progress: Equatable, Sendable {
        /// PDFs Spotlight delivered so far.
        var scanned = 0
        /// Missing file names found among them.
        var found = 0
    }

    /// A file name for comparing: precomposed (NFC) and lowercased, so `u` + `¨` matches `ü`.
    static func key(_ name: String) -> String {
        name.precomposedStringWithCanonicalMapping.lowercased()
    }

    /// The paths among `paths` whose file name is one of `wanted` (`key`s), outside the trash.
    static func matches(_ paths: some Sequence<String>, wanted: Set<String>) -> [String] {
        paths.filter { path in
            let url = URL(fileURLWithPath: path)
            return wanted.contains(key(url.lastPathComponent)) && !url.pathComponents.contains(".Trash")
        }
    }

    /// Searches for `missing` file names; `progress` is called on the main actor while Spotlight
    /// delivers. Ends after `timeout` with what was found by then, and early when the task is
    /// cancelled. Returns the paths of the files found.
    @MainActor
    static func run(
        missing: [String],
        timeout: Duration = .seconds(90),
        progress: @escaping @MainActor (Progress) -> Void
    ) async -> [String] {
        let wanted = Set(missing.map(key))
        guard !wanted.isEmpty else { return [] }
        let search = SpotlightPDFSearch(wanted: wanted) { p in
            Task { @MainActor in progress(p) }
        }
        let timer = Task {
            try? await Task.sleep(for: timeout)
            search.finish()
        }
        defer { timer.cancel() }
        return await withTaskCancellationHandler {
            await search.run()
        } onCancel: {
            search.finish()
        }
    }
}

/// The Spotlight query behind `MoneyMoneyStatementSearch`. Its notifications and the matching
/// run on a serial operation queue, never on the main thread; every member is touched only there.
private final class SpotlightPDFSearch: @unchecked Sendable {
    private let queue: OperationQueue = {
        let q = OperationQueue()
        q.maxConcurrentOperationCount = 1
        q.qualityOfService = .userInitiated
        return q
    }()
    private let query = NSMetadataQuery()
    private let wanted: Set<String>
    private let report: @Sendable (MoneyMoneyStatementSearch.Progress) -> Void
    private var processed = 0
    private var paths: [String] = []
    private var names: Set<String> = []
    private var observers: [NSObjectProtocol] = []
    private var continuation: CheckedContinuation<[String], Never>?
    private var finished = false

    init(wanted: Set<String>, report: @escaping @Sendable (MoneyMoneyStatementSearch.Progress) -> Void) {
        self.wanted = wanted
        self.report = report
    }

    func run() async -> [String] {
        await withCheckedContinuation { continuation in
            queue.addOperation { [self] in
                guard !finished else { return continuation.resume(returning: paths) }
                self.continuation = continuation
                query.operationQueue = queue
                query.searchScopes = [NSMetadataQueryLocalComputerScope]
                query.predicate = NSPredicate(format: "%K == %@", "kMDItemContentTypeTree", "com.adobe.pdf")
                let center = NotificationCenter.default
                observers = [
                    center.addObserver(forName: .NSMetadataQueryGatheringProgress, object: query, queue: queue) { [self] _ in
                        collect()
                    },
                    center.addObserver(forName: .NSMetadataQueryDidFinishGathering, object: query, queue: queue) { [self] _ in
                        collect()
                        stop()
                    },
                ]
                if !query.start() { stop() }
            }
        }
    }

    /// Ends the search with what was found so far (timeout, cancel); safe to call more than once.
    func finish() {
        queue.addOperation { [self] in
            finished = true
            if continuation != nil {
                collect()
                stop()
            }
        }
    }

    private func collect() {
        query.disableUpdates()
        let count = query.resultCount
        var batch: [String] = []
        while processed < count {
            if let path = (query.result(at: processed) as? NSMetadataItem)?
                .value(forAttribute: NSMetadataItemPathKey) as? String {
                batch.append(path)
            }
            processed += 1
        }
        query.enableUpdates()
        for path in MoneyMoneyStatementSearch.matches(batch, wanted: wanted) {
            paths.append(path)
            names.insert(MoneyMoneyStatementSearch.key(URL(fileURLWithPath: path).lastPathComponent))
        }
        report(.init(scanned: processed, found: names.count))
    }

    private func stop() {
        finished = true
        query.stop()
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        continuation?.resume(returning: paths)
        continuation = nil
    }
}
#endif
