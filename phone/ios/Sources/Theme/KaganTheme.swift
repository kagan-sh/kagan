import SwiftUI

enum KaganThemeId: String, CaseIterable, Identifiable, Codable, Sendable {
    case night
    case fjord
    case ember
    case grey

    var id: String { rawValue }

    var label: String {
        switch self {
        case .night: "Night Engraving"
        case .fjord: "Ember Fjord"
        case .ember: "Ember"
        case .grey: "Neutral grey"
        }
    }

    func palette(for scheme: ColorScheme) -> KaganPalette {
        switch (self, scheme) {
        case (.night, .dark): .nightDark
        case (.night, .light): .nightLight
        case (.fjord, .dark): .fjordDark
        case (.fjord, .light): .fjordLight
        case (.ember, .dark): .emberDark
        case (.ember, .light): .emberLight
        case (.grey, .dark): .greyDark
        case (.grey, .light): .greyLight
        @unknown default: .nightDark
        }
    }

    var darkSwatches: [Color] {
        let p = palette(for: .dark)
        return [p.sky, p.bg, p.accent]
    }
}

enum KaganAppearanceMode: String, CaseIterable, Identifiable, Codable, Sendable {
    case dark
    case light
    case system

    var id: String { rawValue }

    var label: String {
        switch self {
        case .dark: "Dark"
        case .light: "Light"
        case .system: "System"
        }
    }

    var preferredColorScheme: ColorScheme? {
        switch self {
        case .dark: .dark
        case .light: .light
        case .system: nil
        }
    }

    func resolvedScheme(system: ColorScheme) -> ColorScheme {
        preferredColorScheme ?? system
    }
}

struct KaganPalette: Equatable, Sendable {
    let sky: Color
    let surface: Color
    let bg: Color
    let hover: Color
    let raised: Color
    let line: Color
    let ink: Color
    let quietInk: Color
    let muted: Color
    let disabledInk: Color
    let accent: Color
    let primaryForeground: Color
    let working: Color
    let needs: Color
    let failed: Color
    let added: Color

    static let nightDark = KaganPalette(
        sky: Color(hex: 0x0B111C),
        surface: Color(hex: 0x0D141F),
        bg: Color(hex: 0x121A28),
        hover: Color(hex: 0x17202E),
        raised: Color(hex: 0x1E2839),
        line: Color(hex: 0x2B3647),
        ink: Color(hex: 0xECE9E1),
        quietInk: Color(hex: 0xC9C8C4),
        muted: Color(hex: 0xA3ADB5),
        disabledInk: Color(hex: 0x646E7A),
        accent: Color(hex: 0xE07A4C),
        primaryForeground: Color(hex: 0x121A28),
        working: Color(hex: 0x8FC7D6),
        needs: Color(hex: 0xECC46E),
        failed: Color(hex: 0xEC959C),
        added: Color(hex: 0xA8C98E)
    )

    static let nightLight = KaganPalette(
        sky: Color(hex: 0xEBE7DB),
        surface: Color(hex: 0xEBE7DC),
        bg: Color(hex: 0xF4F1E8),
        hover: Color(hex: 0xE6E2D7),
        raised: Color(hex: 0xE0DBCF),
        line: Color(hex: 0xC8C2B6),
        ink: Color(hex: 0x191D23),
        quietInk: Color(hex: 0x3D444D),
        muted: Color(hex: 0x59616B),
        disabledInk: Color(hex: 0x8C9096),
        accent: Color(hex: 0xA1400C),
        primaryForeground: Color(hex: 0xF4F1E8),
        working: Color(hex: 0x285F73),
        needs: Color(hex: 0x7C5A10),
        failed: Color(hex: 0xA62F3C),
        added: Color(hex: 0x3C6A2C)
    )

    static let fjordDark = KaganPalette(
        sky: Color(hex: 0x1A1D24),
        surface: Color(hex: 0x1C1F27),
        bg: Color(hex: 0x22262F),
        hover: Color(hex: 0x272C36),
        raised: Color(hex: 0x2F3440),
        line: Color(hex: 0x353B48),
        ink: Color(hex: 0xE5E9F0),
        quietInk: Color(hex: 0xBDC4D0),
        muted: Color(hex: 0xA7AFBF),
        disabledInk: Color(hex: 0x727987),
        accent: Color(hex: 0xF0905F),
        primaryForeground: Color(hex: 0x22262F),
        working: Color(hex: 0x8FC7D6),
        needs: Color(hex: 0xEBC874),
        failed: Color(hex: 0xEC959C),
        added: Color(hex: 0xA8C98E)
    )

    static let fjordLight = KaganPalette(
        sky: Color(hex: 0xE7EBF1),
        surface: Color(hex: 0xE4E8EE),
        bg: Color(hex: 0xEEF1F5),
        hover: Color(hex: 0xDDE3EB),
        raised: Color(hex: 0xD8DEE7),
        line: Color(hex: 0xD3D9E2),
        ink: Color(hex: 0x262B36),
        quietInk: Color(hex: 0x404856),
        muted: Color(hex: 0x535C6C),
        disabledInk: Color(hex: 0x8A92A0),
        accent: Color(hex: 0x9A4116),
        primaryForeground: Color(hex: 0xEEF1F5),
        working: Color(hex: 0x285F73),
        needs: Color(hex: 0x80570A),
        failed: Color(hex: 0xA62F3C),
        added: Color(hex: 0x3C6A2C)
    )

    static let emberDark = KaganPalette(
        sky: Color(hex: 0x0F0E0D),
        surface: Color(hex: 0x121110),
        bg: Color(hex: 0x171614),
        hover: Color(hex: 0x1C1B18),
        raised: Color(hex: 0x24221F),
        line: Color(hex: 0x2A2825),
        ink: Color(hex: 0xECE8E0),
        quietInk: Color(hex: 0xBFB9AE),
        muted: Color(hex: 0x958F84),
        disabledInk: Color(hex: 0x625E56),
        accent: Color(hex: 0xFF8A4C),
        primaryForeground: Color(hex: 0x171614),
        working: Color(hex: 0xECE8E0),
        needs: Color(hex: 0xFF8A4C),
        failed: Color(hex: 0xFF9AA6),
        added: Color(hex: 0x8BC58E)
    )

    static let emberLight = KaganPalette(
        sky: Color(hex: 0xF2F0E9),
        surface: Color(hex: 0xF4F2ED),
        bg: Color(hex: 0xFBFAF7),
        hover: Color(hex: 0xEFECE6),
        raised: Color(hex: 0xE9E5DD),
        line: Color(hex: 0xE6E1D7),
        ink: Color(hex: 0x1C1A17),
        quietInk: Color(hex: 0x4A453D),
        muted: Color(hex: 0x6A645A),
        disabledInk: Color(hex: 0x9C968B),
        accent: Color(hex: 0xB83A06),
        primaryForeground: Color(hex: 0xFBFAF7),
        working: Color(hex: 0x1C1A17),
        needs: Color(hex: 0xB83A06),
        failed: Color(hex: 0xB4233A),
        added: Color(hex: 0x2F6D33)
    )

    static let greyDark = KaganPalette(
        sky: Color(hex: 0x16171A),
        surface: Color(hex: 0x191A1E),
        bg: Color(hex: 0x1E1F24),
        hover: Color(hex: 0x25262C),
        raised: Color(hex: 0x2B2C32),
        line: Color(hex: 0x33343B),
        ink: Color(hex: 0xE4E5E9),
        quietInk: Color(hex: 0xBABCC4),
        muted: Color(hex: 0x9B9DA7),
        disabledInk: Color(hex: 0x676973),
        accent: Color(hex: 0x8FA8FF),
        primaryForeground: Color(hex: 0x1E1F24),
        working: Color(hex: 0x8FA8FF),
        needs: Color(hex: 0xE3C878),
        failed: Color(hex: 0xFF9AA6),
        added: Color(hex: 0x5FBF7A)
    )

    static let greyLight = KaganPalette(
        sky: Color(hex: 0xF3F3F5),
        surface: Color(hex: 0xF6F6F7),
        bg: Color(hex: 0xFFFFFF),
        hover: Color(hex: 0xF0F0F2),
        raised: Color(hex: 0xECECEE),
        line: Color(hex: 0xE2E2E6),
        ink: Color(hex: 0x1D1E23),
        quietInk: Color(hex: 0x454750),
        muted: Color(hex: 0x62646E),
        disabledInk: Color(hex: 0x9597A1),
        accent: Color(hex: 0x3A55C8),
        primaryForeground: Color(hex: 0xFFFFFF),
        working: Color(hex: 0x3A55C8),
        needs: Color(hex: 0x7A5600),
        failed: Color(hex: 0xB4233A),
        added: Color(hex: 0x1F7A3D)
    )
}

extension Color {
    init(hex: UInt32, alpha: Double = 1.0) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: alpha)
    }
}

private struct KaganPaletteKey: EnvironmentKey {
    static let defaultValue: KaganPalette = .nightDark
}

extension EnvironmentValues {
    var kaganPalette: KaganPalette {
        get { self[KaganPaletteKey.self] }
        set { self[KaganPaletteKey.self] = newValue }
    }
}
