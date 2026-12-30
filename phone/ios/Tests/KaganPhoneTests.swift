import XCTest
@testable import Kagan

final class KaganPhoneTests: XCTestCase {
    func testPairingUriParsesValidEndpoints() throws {
        let uri = try ParsedPairingUri.parse("kagan://pair?h=studio-mac&t=9f3a8c12&e=192.168.1.14:8765,100.88.14.9:8765")
        XCTAssertEqual(uri.hostId, "studio-mac")
        XCTAssertEqual(uri.ticket, "9f3a8c12")
        XCTAssertEqual(uri.endpoints, ["192.168.1.14:8765", "100.88.14.9:8765"])
    }

    func testPairingUriRejectsInvalidSchemeAndMissingFields() {
        XCTAssertThrowsError(try ParsedPairingUri.parse("")) { error in
            XCTAssertEqual(error as? PairingUriError, .empty)
        }
        XCTAssertThrowsError(try ParsedPairingUri.parse("https://example.com")) { error in
            XCTAssertEqual(error as? PairingUriError, .invalidScheme)
        }
        XCTAssertThrowsError(try ParsedPairingUri.parse("kagan://pair?h=studio&t=abc")) { error in
            XCTAssertEqual(error as? PairingUriError, .noEndpoints)
        }
    }

    func testAllBuiltInThemesHaveDistinctDarkAndLightPalettes() {
        for theme in KaganThemeId.allCases {
            XCTAssertNotEqual(theme.palette(for: .dark), theme.palette(for: .light))
        }
    }
}
