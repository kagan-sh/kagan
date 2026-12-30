import Foundation
import Security

struct PairedHostCredential: Codable, Equatable, Identifiable, Sendable {
    let id: String
    let name: String
    let endpoint: String
    let hostPubkeyHex: String
    let deviceId: String
    let deviceSeedHex: String
}

enum KeychainStoreError: LocalizedError, Sendable {
    case unexpectedStatus(OSStatus)

    var errorDescription: String? {
        switch self {
        case .unexpectedStatus(let status):
            "Keychain operation failed (\(status))."
        }
    }
}

struct KeychainHostStore: Sendable {
    private let service: String

    init(service: String = "sh.kagan.phone.hosts") {
        self.service = service
    }

    func save(_ credentials: [PairedHostCredential], requireBiometry: Bool = true) throws {
        let data = try JSONEncoder().encode(credentials)
        let deleteQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: "paired-hosts"
        ]
        SecItemDelete(deleteQuery as CFDictionary)

        var addQuery = deleteQuery
        addQuery[kSecValueData as String] = data
        if requireBiometry,
           let access = SecAccessControlCreateWithFlags(
               nil,
               kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
               .biometryCurrentSet,
               nil
           ) {
            addQuery[kSecAttrAccessControl as String] = access
        } else {
            addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        }
        let status = SecItemAdd(addQuery as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw KeychainStoreError.unexpectedStatus(status)
        }
    }

    func load() throws -> [PairedHostCredential] {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: "paired-hosts",
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            return []
        }
        guard status == errSecSuccess, let data = result as? Data else {
            throw KeychainStoreError.unexpectedStatus(status)
        }
        return try JSONDecoder().decode([PairedHostCredential].self, from: data)
    }

    func clear() {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: "paired-hosts"
        ]
        SecItemDelete(query as CFDictionary)
    }
}
