import Foundation
import SwiftUI

enum CompanionRootTab: Hashable, Sendable {
    case threads
    case approvals
    case host
}

enum ThreadDetailTab: String, CaseIterable, Identifiable, Sendable {
    case chat = "Chat"
    case terminal = "Terminal"
    case changes = "Changes"

    var id: String { rawValue }
}

enum ThreadFilter: String, CaseIterable, Identifiable, Sendable {
    case all = "All"
    case needsYou = "Needs you"
    case working = "Working"
    case archived = "Archived"

    var id: String { rawValue }
}

enum HostLinkState: Equatable, Sendable {
    case connected(latencyMs: Int, transport: String)
    case reconnecting(attempt: Int)
    case offline(lastSeen: String)

    var isDegraded: Bool {
        if case .connected = self { return false }
        return true
    }
}

enum SealState: Equatable, Sendable {
    case idle
    case working
    case needs
    case failed
    case ended
    case unread
}

enum TurnState: Equatable, Sendable {
    case waiting
    case answering
    case needsApproval
    case ended
}

struct PairedHostSummary: Identifiable, Equatable, Sendable {
    let id: String
    let name: String
    let endpoint: String
    let transport: String
    let fingerprint: String
    let activePlugins: Int
}

struct PairedDeviceItem: Identifiable, Equatable, Sendable {
    let id: String
    let name: String
    let detail: String
    let isCurrentDevice: Bool
    var revoked: Bool
}

struct ThreadSummary: Identifiable, Equatable, Sendable {
    let id: String
    let project: String
    var title: String
    var branch: String
    var provider: String
    var seal: SealState
    var subtitle: String
    var timestamp: String
    var unread: Bool
    var isChild: Bool
    var archived: Bool
}

struct PendingApprovalItem: Identifiable, Equatable, Sendable {
    let id: String
    let threadId: String
    let threadTitle: String
    let scope: String
    let title: String
    let command: String
    let caution: String?
}

struct ChatEntry: Identifiable, Equatable, Sendable {
    enum Kind: Equatable, Sendable {
        case user(String)
        case turnGroup(summary: String, steps: [String], tail: String?)
        case agent(text: String, codeTitle: String?, code: String?)
    }

    let id: String
    let kind: Kind
}

struct QueuedPrompt: Identifiable, Equatable, Sendable {
    let id: String
    let text: String
}

struct DiffLine: Identifiable, Equatable, Sendable {
    enum Kind: Sendable { case context, add, remove, fold }
    let id: String
    let lineNumber: String
    let text: String
    let kind: Kind
}

struct DiffFileItem: Identifiable, Equatable, Sendable {
    let id: String
    let path: String
    let added: Int
    let removed: Int
    var viewed: Bool
    let lines: [DiffLine]
}

@Observable
@MainActor
final class CompanionStore {
    private let defaults: UserDefaults
    private let keychain: KeychainHostStore

    var themeId: KaganThemeId {
        didSet { defaults.set(themeId.rawValue, forKey: "kagan.themeId") }
    }
    var appearanceMode: KaganAppearanceMode {
        didSet { defaults.set(appearanceMode.rawValue, forKey: "kagan.appearanceMode") }
    }

    var rootTab: CompanionRootTab = .threads
    var showPairSheet: Bool = false
    var showNewThreadSheet: Bool = false
    var pendingPairUri: String = ""

    var linkState: HostLinkState = .connected(latencyMs: 11, transport: "LAN")
    var hosts: [PairedHostSummary]
    var activeHostId: String
    var devices: [PairedDeviceItem]

    var threadFilter: ThreadFilter = .all
    var threadQuery: String = ""
    var threads: [ThreadSummary]
    var lastArchivedId: String?

    var approvals: [PendingApprovalItem]
    var entries: [ChatEntry]
    var queued: [QueuedPrompt] = []
    var turnState: TurnState = .needsApproval
    var approvalModeRisky: Bool = false
    var selectedModel: String = "Sonnet 4.5"

    var terminalOutput: String
    var ctrlLatched: Bool = false
    var diffFiles: [DiffFileItem]

    var activeHost: PairedHostSummary {
        hosts.first(where: { $0.id == activeHostId }) ?? hosts[0]
    }

    init(
        defaults: UserDefaults = .standard,
        keychain: KeychainHostStore = KeychainHostStore()
    ) {
        self.defaults = defaults
        self.keychain = keychain
        let savedTheme = defaults.string(forKey: "kagan.themeId").flatMap(KaganThemeId.init(rawValue:))
        let savedMode = defaults.string(forKey: "kagan.appearanceMode").flatMap(KaganAppearanceMode.init(rawValue:))
        self.themeId = savedTheme ?? .night
        self.appearanceMode = savedMode ?? .dark

        let studio = PairedHostSummary(
            id: "studio-mac",
            name: "Studio Mac",
            endpoint: "192.168.1.14:8765",
            transport: "LAN",
            fingerprint: "8f3a…c91e",
            activePlugins: 3
        )
        let linuxBox = PairedHostSummary(
            id: "linux-box",
            name: "Linux Dev Box",
            endpoint: "100.88.14.9:8765",
            transport: "Tailscale",
            fingerprint: "4c12…9a04",
            activePlugins: 2
        )
        self.hosts = [studio, linuxBox]
        self.activeHostId = studio.id
        self.devices = [
            PairedDeviceItem(id: "d1", name: "iPhone 16 Pro", detail: "This device · Face ID Keychain", isCurrentDevice: true, revoked: false),
            PairedDeviceItem(id: "d2", name: "iPad Pro", detail: "Last seen 2h ago", isCurrentDevice: false, revoked: false)
        ]

        self.threads = [
            ThreadSummary(id: "t1", project: "kagan", title: "iOS companion shell & pairing", branch: "feat/ios-shell", provider: "Claude", seal: .needs, subtitle: "Needs approval · feat/ios-shell", timestamp: "1m", unread: true, isChild: false, archived: false),
            ThreadSummary(id: "t2", project: "kagan", title: "Cut release v0.33.2", branch: "main", provider: "Terminal", seal: .working, subtitle: "Working · release.yml running", timestamp: "now", unread: false, isChild: false, archived: false),
            ThreadSummary(id: "t3", project: "kagan", title: "Jony Ive craft audit", branch: "feat/ios-shell", provider: "Codex", seal: .working, subtitle: "Working · Reading palette.rs", timestamp: "3m", unread: false, isChild: true, archived: false),
            ThreadSummary(id: "t4", project: "plugins", title: "Usage footer popover", branch: "main", provider: "Claude", seal: .needs, subtitle: "Needs permission · dev.kagan.usage", timestamp: "14m", unread: true, isChild: false, archived: false),
            ThreadSummary(id: "t5", project: "Personal", title: "Portfolio allocation notes", branch: "Personal", provider: "Claude", seal: .unread, subtitle: "Worked 18s · Personal", timestamp: "28m", unread: false, isChild: false, archived: false),
            ThreadSummary(id: "t6", project: "kagan", title: "Right-edge rail & Cmd+F", branch: "main", provider: "Claude", seal: .ended, subtitle: "Archived · merged PR #433", timestamp: "3h", unread: false, isChild: false, archived: true)
        ]

        self.approvals = [
            PendingApprovalItem(id: "a1", threadId: "t1", threadTitle: "iOS companion shell & pairing", scope: "kagan", title: "Run command on Studio Mac?", command: "cargo check -p kg-phone --target aarch64-apple-ios-sim", caution: nil),
            PendingApprovalItem(id: "a2", threadId: "t4", threadTitle: "Usage footer popover", scope: "plugin", title: "Allow dev.kagan.usage to read ~/.codex?", command: "Grant read access to ~/.codex on Studio Mac", caution: "Plugin runs on your host; iPhone signs the approval receipt.")
        ]

        self.entries = [
            ChatEntry(id: "e1", kind: .user("Wire the iOS companion shell to kg-phone with Noise IK Keychain storage and Face ID.")),
            ChatEntry(id: "e2", kind: .turnGroup(
                summary: "Worked for 12s · 5 steps",
                steps: [
                    "Explored 4 files, searched 2 times",
                    "Edit crates/phone/src/pairing.rs",
                    "Execute cargo t -p kg-phone --offline"
                ],
                tail: "PASS [0.011s] pairing::parses_qr_uri\nPASS [0.008s] navigation::switches_tabs\nSummary: 5 passed, 0 failed"
            )),
            ChatEntry(id: "e3", kind: .agent(
                text: "Connected kg-phone to the iOS companion entry point and persisted host keys in Keychain behind Face ID.",
                codeTitle: "KeychainHostStore.swift",
                code: "let access = SecAccessControlCreateWithFlags(\n  nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,\n  .biometryCurrentSet, nil)"
            ))
        ]

        self.terminalOutput = """
        studio-mac ~/kagan (feat/ios-shell) % cargo t -p kg-phone
           Compiling kg-phone v0.27.0
            Finished test profile in 1.42s
                PASS [0.012s] pairing::parses_qr_uri
                PASS [0.008s] navigation::switches_tabs
                PASS [0.010s] state::replays_approvals
             Summary 5 passed, 0 failed
        studio-mac ~/kagan % 
        """

        self.diffFiles = [
            DiffFileItem(
                id: "df1",
                path: "phone/ios/Sources/Model/KeychainHostStore.swift",
                added: 46,
                removed: 0,
                viewed: false,
                lines: [
                    DiffLine(id: "l1", lineNumber: "1", text: "import Foundation", kind: .context),
                    DiffLine(id: "l2", lineNumber: "2", text: "+import Security", kind: .add),
                    DiffLine(id: "l3", lineNumber: "3", text: "+struct KeychainHostStore: Sendable {", kind: .add),
                    DiffLine(id: "l4", lineNumber: "4", text: "+  func save(_ credentials: [PairedHostCredential]) throws", kind: .add),
                    DiffLine(id: "l5", lineNumber: "5", text: "+}", kind: .add)
                ]
            ),
            DiffFileItem(
                id: "df2",
                path: "crates/phone/src/theme.rs",
                added: 24,
                removed: 4,
                viewed: true,
                lines: [
                    DiffLine(id: "l6", lineNumber: "…", text: "19 unmodified lines", kind: .fold),
                    DiffLine(id: "l7", lineNumber: "12", text: "-pub enum Theme { Dark }", kind: .remove),
                    DiffLine(id: "l8", lineNumber: "12", text: "+pub enum PhoneThemeId { Night, Fjord, Ember, Grey }", kind: .add),
                    DiffLine(id: "l9", lineNumber: "13", text: " impl ThemeSource for PhoneThemeSource {", kind: .context)
                ]
            )
        ]

        if let stored = try? keychain.load(), stored.isEmpty {
            // Fresh launch starts ready to inspect or pair.
        }
    }

    var filteredThreads: [ThreadSummary] {
        let query = threadQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return threads.filter { thread in
            let matchesFilter: Bool = switch threadFilter {
            case .all: !thread.archived
            case .needsYou: !thread.archived && thread.seal == .needs
            case .working: !thread.archived && thread.seal == .working
            case .archived: thread.archived
            }
            let matchesQuery = query.isEmpty
                || thread.title.lowercased().contains(query)
                || thread.project.lowercased().contains(query)
                || thread.branch.lowercased().contains(query)
            return matchesFilter && matchesQuery
        }
    }

    var groupedProjects: [(project: String, items: [ThreadSummary])] {
        var order: [String] = []
        var map: [String: [ThreadSummary]] = [:]
        for item in filteredThreads {
            if map[item.project] == nil { order.append(item.project) }
            map[item.project, default: []].append(item)
        }
        return order.map { ($0, map[$0] ?? []) }
    }

    func handleIncomingUrl(_ url: URL) {
        guard url.scheme == "kagan", url.host == "pair" else { return }
        pendingPairUri = url.absoluteString
        showPairSheet = true
    }

    func completePairing(uri: ParsedPairingUri, deviceName: String) {
        let host = PairedHostSummary(
            id: uri.hostId,
            name: uri.hostId,
            endpoint: uri.endpoints.first ?? "",
            transport: "LAN",
            fingerprint: String(uri.ticket.prefix(8)),
            activePlugins: 3
        )
        if !hosts.contains(where: { $0.id == host.id }) {
            hosts.insert(host, at: 0)
        }
        activeHostId = host.id
        linkState = .connected(latencyMs: 11, transport: "LAN")
        let creds = hosts.map {
            PairedHostCredential(
                id: $0.id,
                name: $0.name,
                endpoint: $0.endpoint,
                hostPubkeyHex: $0.fingerprint,
                deviceId: deviceName,
                deviceSeedHex: uri.ticket
            )
        }
        try? keychain.save(creds, requireBiometry: true)
        showPairSheet = false
        rootTab = .threads
    }

    func sendPrompt(_ raw: String) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        if turnState == .answering {
            queued.append(QueuedPrompt(id: UUID().uuidString, text: text))
        } else {
            entries.append(ChatEntry(id: UUID().uuidString, kind: .user(text)))
            turnState = .answering
        }
    }

    func steerQueued(_ item: QueuedPrompt) {
        queued.removeAll { $0.id == item.id }
        entries.append(ChatEntry(id: UUID().uuidString, kind: .user(item.text)))
        turnState = .answering
    }

    func deleteQueued(_ item: QueuedPrompt) {
        queued.removeAll { $0.id == item.id }
    }

    func cancelTurn() {
        turnState = .waiting
    }

    func restartThread() {
        turnState = .waiting
    }

    func resolveApproval(id: String, allow: Bool) {
        approvals.removeAll { $0.id == id }
        if turnState == .needsApproval {
            turnState = allow ? .answering : .waiting
        }
    }

    func archiveThread(_ id: String) {
        guard let idx = threads.firstIndex(where: { $0.id == id }) else { return }
        threads[idx].archived = true
        lastArchivedId = id
    }

    func undoArchive() {
        guard let id = lastArchivedId,
              let idx = threads.firstIndex(where: { $0.id == id }) else { return }
        threads[idx].archived = false
        lastArchivedId = nil
    }

    func restoreThread(_ id: String) {
        guard let idx = threads.firstIndex(where: { $0.id == id }) else { return }
        threads[idx].archived = false
    }

    func startNewThread(project: String, title: String, provider: String, runAsChat: Bool, newWorktree: Bool) -> ThreadSummary {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let thread = ThreadSummary(
            id: UUID().uuidString,
            project: project,
            title: trimmed.isEmpty ? "New \(provider) thread" : trimmed,
            branch: newWorktree ? "feat/mobile-task" : "main",
            provider: provider,
            seal: .working,
            subtitle: runAsChat ? "Working · starting turn" : "Terminal · live PTY",
            timestamp: "now",
            unread: false,
            isChild: false,
            archived: false
        )
        threads.insert(thread, at: 0)
        turnState = .waiting
        showNewThreadSheet = false
        return thread
    }

    func sendSoftKey(_ key: String) {
        let emitted = ctrlLatched ? "^\(key)" : key
        terminalOutput += "\(emitted) "
        ctrlLatched = false
    }

    func toggleDiffViewed(_ id: String) {
        guard let idx = diffFiles.firstIndex(where: { $0.id == id }) else { return }
        diffFiles[idx].viewed.toggle()
    }

    func revokeDevice(_ id: String) {
        guard let idx = devices.firstIndex(where: { $0.id == id }) else { return }
        devices[idx].revoked = true
    }
}
