import Foundation
import Testing

@testable import MP3Player

@MainActor
struct MusicSourcesTests {
    private let defaults = UserDefaults(suiteName: UUID().uuidString)!
    /// Lies in the app's container, so it looks like the folder of an app.
    private let appFolder = URL.temporaryDirectory
        .appending(path: "\(UUID().uuidString)/Documents", directoryHint: .isDirectory)

    init() throws {
        try FileManager.default.createDirectory(at: appFolder, withIntermediateDirectories: true)
    }

    @Test func remembersFoldersAndTheirGivenNames() async throws {
        let sources = MusicSources(defaults: defaults)
        let source = try sources.add(appFolder)
        #expect(source.name == nil)
        sources.rename(source.id, to: "  ")
        #expect(sources.sources[0].name == nil)
        sources.rename(source.id, to: " LocalSend ")

        let restarted = MusicSources(defaults: defaults)
        #expect(restarted.sources.map(\.name) == ["LocalSend"])
        #expect(restarted.sources[0].url == nil)
        await restarted.refresh()
        #expect(restarted.sources[0].name == "LocalSend")
        #expect(
            restarted.sources[0].url?.resolvingSymlinksInPath()
                == appFolder.resolvingSymlinksInPath())
        #expect(try restarted.add(appFolder).id == source.id)
        #expect(restarted.sources.count == 1)
    }

    @Test func asksAgainForNamesStoredByEarlierVersions() async throws {
        let sources = MusicSources(defaults: defaults)
        sources.rename(try sources.add(appFolder).id, to: "Documents")
        let updated = MusicSources(defaults: defaults)
        await updated.refresh()
        #expect(updated.sources.map(\.name) == [nil])
    }

    @Test func keepsUnreachableFoldersInTheList() async throws {
        let sources = MusicSources(defaults: defaults)
        sources.rename(try sources.add(appFolder).id, to: "Platte")
        try FileManager.default.removeItem(at: appFolder)
        let restarted = MusicSources(defaults: defaults)
        await restarted.refresh()
        #expect(restarted.sources.map(\.name) == ["Platte"])
        #expect(restarted.sources[0].url == nil)
        restarted.remove(restarted.sources[0].id)
        #expect(MusicSources(defaults: defaults).sources.isEmpty)
    }
}
