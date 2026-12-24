import XCTest

/// Walks through the app with a silent test file.
final class SmokeTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUpWithError() throws {
        continueAfterFailure = false
        app = XCUIApplication()
        let fixture = try XCTUnwrap(
            Bundle(for: Self.self).path(forResource: "silence-10s", ofType: "mp3"))
        app.launchEnvironment["UITEST_IMPORT"] =
            ProcessInfo.processInfo.environment["UITEST_FILE"] ?? fixture
        app.launch()
    }

    func testPlaysAnImportedTrack() {
        app.staticTexts["Test"].tap()
        let row = app.cells.firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10))
        capture("Playlist")
        row.tap()

        let mini = app.buttons["miniPlayer"]
        XCTAssertTrue(mini.waitForExistence(timeout: 5))
        mini.tap()
        let position = app.staticTexts["position"]
        XCTAssertTrue(position.waitForExistence(timeout: 5))
        // The position only moves if the audio output takes samples.
        let start = position.label
        expect(position, "label != '\(start)'")
        capture("Vollansicht")

        let playPause = app.buttons["playPause"].firstMatch
        playPause.tap()
        expect(playPause, "label == 'Wiedergabe'")
        let paused = position.label
        Thread.sleep(forTimeInterval: 1.5)
        XCTAssertEqual(position.label, paused)
        playPause.tap()
        expect(playPause, "label == 'Pause'")

        // Back to the start, so that the short file does not end meanwhile.
        let seekBar = app.descendants(matching: .any)["seekBar"].firstMatch
        seekBar.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.5)).press(
            forDuration: 0.05,
            thenDragTo: seekBar.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5)))
        XCTAssertLessThanOrEqual(seconds(position.label), 3, "did not seek")
        let left = seconds(position.label)
        XCUIDevice.shared.press(.home)
        Thread.sleep(forTimeInterval: 3)
        app.activate()
        XCTAssertGreaterThanOrEqual(seconds(position.label), left + 3, "stopped in background")

        app.swipeDown(velocity: .fast)
        expect(position, "exists == false")
    }

    func testEqualizerAndStations() {
        app.tabBars.buttons["Equalizer"].tap()
        let band = app.descendants(matching: .any)["band 1k"].firstMatch
        XCTAssertTrue(band.waitForExistence(timeout: 5))
        let start = band.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        start.press(
            forDuration: 0.05,
            thenDragTo: band.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)))
        XCTAssertNotEqual(band.value as? String, "0 Dezibel")
        capture("Equalizer")
        app.buttons["Zurücksetzen"].tap()
        expect(band, "value == '0 Dezibel'")

        app.tabBars.buttons["Radio"].tap()
        app.buttons["Neuer Sender"].tap()
        app.textFields["Name"].tap()
        app.textFields["Name"].typeText("Testsender")
        app.buttons["Sichern"].tap()
        XCTAssertTrue(app.staticTexts["Bitte eine Adresse eingeben."].waitForExistence(timeout: 3))
        app.textFields["Adresse (https://…)"].tap()
        app.textFields["Adresse (https://…)"].typeText(
            ProcessInfo.processInfo.environment["UITEST_STATION"] ?? "http://127.0.0.1:9/stream")
        app.buttons["Sichern"].tap()
        let station = app.buttons["Testsender"]
        XCTAssertTrue(station.waitForExistence(timeout: 3))
        station.tap()
        XCTAssertTrue(app.buttons["miniPlayer"].waitForExistence(timeout: 5))
        if ProcessInfo.processInfo.environment["UITEST_STATION"] != nil {
            app.buttons["miniPlayer"].tap()
            Thread.sleep(forTimeInterval: 8)
            XCTAssertFalse(app.staticTexts["Verbinde …"].exists)
        }
        capture("Radio")
    }

    /// Seconds of a label like "0:07".
    private func seconds(_ label: String) -> Int {
        label.split(separator: ":").reduce(0) { $0 * 60 + (Int($1) ?? 0) }
    }

    private func expect(_ element: XCUIElement, _ condition: String) {
        let result = XCTWaiter().wait(
            for: [
                XCTNSPredicateExpectation(
                    predicate: NSPredicate(format: condition), object: element)
            ], timeout: 6)
        XCTAssertEqual(result, .completed, condition)
    }

    private func capture(_ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
