import Foundation

enum PairingUriError: LocalizedError, Equatable, Sendable {
    case empty
    case invalidScheme
    case missingHost
    case missingTicket
    case noEndpoints

    var errorDescription: String? {
        switch self {
        case .empty: "Enter or scan a pairing URI from Kagan Desktop."
        case .invalidScheme: "Pairing URI must start with kagan://pair."
        case .missingHost: "Pairing URI is missing the host key."
        case .missingTicket: "Pairing URI is missing the one-time ticket."
        case .noEndpoints: "Pairing URI has no reachable host endpoints."
        }
    }
}

struct ParsedPairingUri: Equatable, Sendable {
    let hostId: String
    let ticket: String
    let endpoints: [String]
    let raw: String

    static func parse(_ raw: String) throws -> ParsedPairingUri {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { throw PairingUriError.empty }
        guard let components = URLComponents(string: trimmed),
              components.scheme == "kagan",
              components.host == "pair" else {
            throw PairingUriError.invalidScheme
        }
        let items = components.queryItems ?? []
        let hostId = items.first(where: { $0.name == "h" })?.value?.trimmingCharacters(in: .whitespaces) ?? ""
        guard !hostId.isEmpty else { throw PairingUriError.missingHost }
        let ticket = items.first(where: { $0.name == "t" })?.value?.trimmingCharacters(in: .whitespaces) ?? ""
        guard !ticket.isEmpty else { throw PairingUriError.missingTicket }
        let endpoints = items
            .filter { $0.name == "e" }
            .compactMap(\.value)
            .flatMap { $0.split(separator: ",").map(String.init) }
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
        guard !endpoints.isEmpty else { throw PairingUriError.noEndpoints }
        return ParsedPairingUri(hostId: hostId, ticket: ticket, endpoints: endpoints, raw: trimmed)
    }
}
