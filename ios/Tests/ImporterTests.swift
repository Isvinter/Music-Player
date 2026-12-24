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
        let summary = importer().run([outside]) { progress.append($0) }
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
        let full = Importer(folders: folders) { _ in throw AppError.Storage(reason: "voll") }
        let summary = full.run(files)
        #expect(summary.added == 0 && summary.stoppedBy is AppError)
        #expect(musicFiles() == [])
    }

    private func importer() -> Importer {
        Importer(folders: folders) { [library, playlist] in
            try library.addTracks(playlistId: playlist, paths: $0)
        }
    }

    private func run(_ urls: [URL]) -> ImportSummary { importer().run(urls) }

    private func musicFiles() -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: folders.music.path)) ?? []).sorted()
    }

    @discardableResult
    private func write(_ data: Data, to url: URL) throws -> URL {
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try data.write(to: url)
        return url
    }
}
