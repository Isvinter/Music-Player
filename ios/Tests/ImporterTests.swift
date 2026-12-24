import Foundation
import Testing

@testable import MP3Player

/// Uses the real library on temporary folders.
final class ImporterTests {
    private let root = URL.temporaryDirectory.appending(path: UUID().uuidString)
    private let folders: Folders
    private let outside: URL
    private let library: Library
    private let playlist: String
    private let fixture: Data

    init() throws {
        folders = Folders(
            documents: root.appending(path: "Documents"), data: root.appending(path: "Data"))
        outside = root.appending(path: "outside")
        try FileManager.default.createDirectory(at: outside, withIntermediateDirectories: true)
        library = try Library.open(
            dataDir: folders.data.path, documentsDir: folders.documents.path)
        playlist = try library.createPlaylist(name: "Test").id
        let url = try #require(
            Bundle(for: ImporterTests.self).url(forResource: "silence-10s", withExtension: "mp3"))
        fixture = try Data(contentsOf: url)
    }

    deinit { try? FileManager.default.removeItem(at: root) }

    @Test func copiesFilesIntoTheMusicFolder() throws {
        let file = try write(fixture, to: outside.appending(path: "Band - Lied.mp3"))
        let summary = run([file])
        #expect(summary.added == 1 && summary.skipped == 0)
        #expect(musicFiles() == ["Band - Lied.mp3"])
        #expect(FileManager.default.fileExists(atPath: file.path))
        #expect(try library.tracks(playlistId: playlist).map(\.missing) == [false])
    }

    @Test func searchesFoldersRecursivelyInNaturalOrder() throws {
        for name in ["10 c.mp3", "2 b.MP3", "sub/1 a.mp3", "cover.jpg"] {
            try write(fixture + Data(name.utf8), to: outside.appending(path: name))
        }
        var progress: [ImportProgress] = []
        let summary = run([outside]) { progress.append($0) }
        #expect(summary.added == 3)
        #expect(progress.first == ImportProgress(done: 0, total: 3))
        #expect(progress.last == ImportProgress(done: 3, total: 3))
        #expect(try library.tracks(playlistId: playlist).map(\.title) == ["2 b", "10 c", "1 a"])
    }

    @Test func reusesIdenticalCopies() throws {
        let file = try write(fixture, to: outside.appending(path: "a.mp3"))
        #expect(run([file, file]).added == 2)
        #expect(musicFiles() == ["a.mp3"])
    }

    @Test func numbersDifferentFilesOfTheSameName() throws {
        let first = try write(fixture, to: outside.appending(path: "x/a.mp3"))
        let second = try write(fixture + Data([0]), to: outside.appending(path: "y/a.mp3"))
        #expect(run([first, second]).added == 2)
        #expect(musicFiles() == ["a 2.mp3", "a.mp3"])
        #expect(run([first, second]).added == 2)
        #expect(musicFiles() == ["a 2.mp3", "a.mp3"])
    }

    @Test func keepsTheFoldersOfAlbums() throws {
        try write(fixture, to: outside.appending(path: "Band/Album/01.mp3"))
        let summary = run([outside.appending(path: "Band")])
        #expect(summary.added == 1)
        #expect(musicFiles() == ["Band/Album/01.mp3"])
        let copy = folders.music.appending(path: "Band/Album/01.mp3")
        try FileManager.default.removeItem(at: copy)
        folders.removeEmptyFolders(above: copy)
        #expect(try FileManager.default.contentsOfDirectory(atPath: folders.music.path) == [])
    }

    @Test func refusesWhatDoesNotFit() throws {
        let file = try write(fixture, to: outside.appending(path: "a.mp3"))
        var importer = Importer(folders: folders)
        importer.availableSpace = { 500_000_100 }
        let summary = importer.run(plan([file]), add: add)
        #expect(
            summary.stoppedBy as? NotEnoughSpace
                == NotEnoughSpace(needed: Int64(fixture.count), available: 100))
        #expect(musicFiles() == [])
    }

    @Test func cancellingKeepsFinishedTracks() throws {
        let files = try (1...3).map {
            try write(fixture, to: outside.appending(path: "\($0).mp3"))
        }
        var importer = Importer(folders: folders)
        let done = Counter()
        importer.isCancelled = { done.value == 2 }
        let summary = importer.run(plan(files), onProgress: { done.value = $0.done }, add: add)
        #expect(summary.cancelled && summary.added == 2)
        #expect(musicFiles() == ["1.mp3", "2.mp3"])
    }

    @Test func skipsBrokenFilesAndRemovesTheirCopy() throws {
        let broken = try write(Data("kein mp3".utf8), to: outside.appending(path: "kaputt.mp3"))
        let good = try write(fixture, to: outside.appending(path: "gut.mp3"))
        let summary = run([broken, outside.appending(path: "weg.mp3"), good])
        #expect(summary.added == 1 && summary.skipped == 2)
        #expect(summary.stoppedBy == nil)
        #expect(musicFiles() == ["gut.mp3"])
    }

    @Test func doesNotCopyFilesAlreadyInTheApp() throws {
        let file = try write(fixture, to: folders.documents.appending(path: "Finder/a.mp3"))
        #expect(run([file]).added == 1)
        #expect(musicFiles() == [])
    }

    @Test func stopsWhenStorageIsFull() throws {
        let files = try ["a.mp3", "b.mp3"].map {
            try write(fixture, to: outside.appending(path: $0))
        }
        let summary = Importer(folders: folders).run(plan(files)) { _, _ in
            throw AppError.Storage(reason: "voll")
        }
        #expect(summary.added == 0 && summary.stoppedBy is AppError)
        #expect(musicFiles() == [])
    }

    private final class Counter { var value = 0 }

    /// `outside` is the shared folder for folders below it, and files are
    /// chosen one by one.
    private func plan(_ urls: [URL]) -> [ImportGroup] {
        let items = urls.map { url in
            let isFolder = url.hasDirectoryPath || (try? url.checkResourceIsReachable()) == true
                && url.pathExtension.isEmpty
            return ImportItem(
                url: url, isFolder: isFolder,
                root: isFolder ? outside : url.deletingLastPathComponent())
        }
        return ImportPlan.groups(for: items, target: .playlist(id: playlist))
    }

    private func add(_ group: ImportGroup, _ paths: [String]) throws -> AddResult {
        try library.addTracks(playlistId: playlist, paths: paths)
    }

    private func run(
        _ urls: [URL], onProgress: (ImportProgress) -> Void = { _ in }
    ) -> ImportSummary {
        Importer(folders: folders).run(plan(urls), onProgress: onProgress, add: add)
    }

    /// Paths below the music folder.
    private func musicFiles() -> [String] {
        ((try? FileManager.default.subpathsOfDirectory(atPath: folders.music.path)) ?? [])
            .filter { $0.hasSuffix(".mp3") }.sorted()
    }

    @discardableResult
    private func write(_ data: Data, to url: URL) throws -> URL {
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: url)
        return url
    }
}

struct ImportPlanTests {
    private let root = URL.temporaryDirectory.appending(path: "Plan \(UUID().uuidString)/Sammlung")

    @Test func makesOnePlaylistPerAlbum() throws {
        try create(
            "Band/Erstes/01.mp3", "Band/Erstes/02.mp3", "Band/Zweites/CD 1/01.mp3",
            "Band/Zweites/CD2/01.mp3", "Band/lose.mp3", "Band/Zweites/cover.jpg")
        #expect(
            names([folder("Band")], .perAlbum)
                == ["Band – Erstes": 2, "Band": 1, "Band – Zweites": 2])
    }

    @Test func makesOnePlaylistPerChosenFolder() throws {
        try create("Band/Erstes/01.mp3", "Band/Zweites/01.mp3", "Andere/Album/01.mp3")
        #expect(
            names([folder("Band"), folder("Andere/Album")], .perSelection)
                == ["Band": 2, "Andere – Album": 1])
    }

    @Test func putsEverythingIntoOnePlaylist() throws {
        try create("Band/Erstes/01.mp3", "x.mp3")
        let file = ImportItem(url: root.appending(path: "x.mp3"), isFolder: false, root: root)
        let groups = ImportPlan.groups(for: [folder("Band"), file], target: .playlist(id: "1"))
        #expect(groups.map(\.playlist) == [nil])
        #expect(groups[0].files.map(\.path) == [["Band", "Erstes", "01.mp3"], ["x.mp3"]])
    }

    @Test func namesLooseFilesAfterTheSharedFolder() throws {
        try create("x.mp3")
        let file = ImportItem(url: root.appending(path: "x.mp3"), isFolder: false, root: root)
        #expect(names([file], .perAlbum) == ["Sammlung": 1])
    }

    @Test func knowsTheVisibleNamesOfSystemFolders() {
        let app = URL(filePath: "/private/var/mobile/Containers/Data/Application/1/Documents")
        #expect(app.visibleName == nil)
        #expect(app.appending(path: "Alben").visibleName == "Alben")
        #expect(URL(filePath: "/x/Documents").visibleName == "Documents")
        #expect(URL(filePath: "/x/File Provider Storage").visibleName == "Auf meinem iPhone")
    }

    @Test @MainActor func aSelectedFolderReplacesItsContents() {
        let selection = BrowserSelection()
        selection.insert(folder("Band/Album"))
        selection.insert(folder("Bandwurm"))
        selection.insert(folder("Band"))
        #expect(selection.items == [folder("Band"), folder("Bandwurm")])
        #expect(selection.covers(root.appending(path: "Band/Album")))
        #expect(!selection.covers(root.appending(path: "Bandit")))
    }

    @Test @MainActor func selectsThousandsOfFoldersAtOnce() {
        let selection = BrowserSelection()
        selection.insert(folder("Band 7/Album"))
        let start = ContinuousClock.now
        selection.insertAll((0..<10_000).map { folder("Band \($0)") })
        #expect(selection.items.count == 10_000)
        #expect(ContinuousClock.now - start < .seconds(2))
    }

    private func names(_ items: [ImportItem], _ target: ImportTarget) -> [String?: Int] {
        let groups = ImportPlan.groups(for: items, target: target)
        return Dictionary(uniqueKeysWithValues: groups.map { ($0.playlist, $0.files.count) })
    }

    private func folder(_ path: String) -> ImportItem {
        ImportItem(url: root.appending(path: path), isFolder: true, root: root)
    }

    private func create(_ paths: String...) throws {
        for path in paths {
            let url = root.appending(path: path)
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data().write(to: url)
        }
    }
}
