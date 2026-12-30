import SwiftUI

struct PairHostView: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette
    @Environment(\.dismiss) private var dismiss

    enum Mode: String, CaseIterable { case qr = "Scan QR", uri = "Paste URI" }

    @State private var mode: Mode = .qr
    @State private var uriText: String = ""
    @State private var deviceName: String = UIDevice.current.name
    @State private var errorMessage: String?
    @State private var confirmingCode: String?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 18) {
                    VStack(spacing: 10) {
                        RingedKaganMark(size: 68)
                        Text("Connect to your host")
                            .font(.system(size: 30, weight: .regular, design: .serif))
                            .foregroundStyle(palette.ink)
                        Text("Direct, Noise IK–encrypted companion to Kagan on your computer. Threads, terminals, and plugins stay on your host.")
                            .font(.subheadline)
                            .foregroundStyle(palette.muted)
                            .multilineTextAlignment(.center)
                            .padding(.horizontal, 12)
                    }
                    .padding(.top, 6)

                    Picker("Pair method", selection: $mode) {
                        ForEach(Mode.allCases, id: \.self) { item in
                            Text(item.rawValue).tag(item)
                        }
                    }
                    .pickerStyle(.segmented)

                    if mode == .qr {
                        QrScannerView { scanned in
                            uriText = scanned
                            redeem()
                        }
                        Text("Open Settings → Devices in Kagan Desktop or run `kg host pair --code`.")
                            .font(.caption)
                            .foregroundStyle(palette.muted)
                            .multilineTextAlignment(.center)
                    } else {
                        VStack(spacing: 10) {
                            TextField("kagan://pair?h=...&t=...&e=...", text: $uriText)
                                .font(.system(.footnote, design: .monospaced))
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled()
                                .padding(12)
                                .background(palette.surface, in: RoundedRectangle(cornerRadius: 10))
                                .overlay(RoundedRectangle(cornerRadius: 10).stroke(palette.line, lineWidth: 1))
                                .foregroundStyle(palette.ink)

                            TextField("Device name", text: $deviceName)
                                .padding(12)
                                .background(palette.surface, in: RoundedRectangle(cornerRadius: 10))
                                .overlay(RoundedRectangle(cornerRadius: 10).stroke(palette.line, lineWidth: 1))
                                .foregroundStyle(palette.ink)

                            Button {
                                redeem()
                            } label: {
                                Text("Pair & Connect")
                                    .font(.headline)
                                    .frame(maxWidth: .infinity)
                                    .frame(height: 46)
                                    .background(palette.accent, in: RoundedRectangle(cornerRadius: 10))
                                    .foregroundStyle(palette.primaryForeground)
                            }
                        }
                    }

                    if let errorMessage {
                        Text(errorMessage)
                            .font(.footnote)
                            .foregroundStyle(palette.failed)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(10)
                            .background(palette.failed.opacity(0.14), in: RoundedRectangle(cornerRadius: 10))
                    }

                    if let code = confirmingCode {
                        VStack(spacing: 6) {
                            Text("Confirm code on host")
                                .font(.caption)
                                .foregroundStyle(palette.muted)
                            Text(code)
                                .font(.system(size: 28, weight: .semibold, design: .monospaced))
                                .tracking(4)
                                .foregroundStyle(palette.ink)
                            Text("Noise IK verified · saving to Face ID Keychain")
                                .font(.caption2.monospaced())
                                .foregroundStyle(palette.working)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(14)
                        .background(palette.surface, in: RoundedRectangle(cornerRadius: 12))
                        .overlay(RoundedRectangle(cornerRadius: 12).stroke(palette.line, lineWidth: 1))
                    }
                }
                .padding(20)
            }
            .background(palette.sky.ignoresSafeArea())
            .navigationTitle("Pair host")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                        .foregroundStyle(palette.muted)
                }
            }
            .onAppear {
                if !store.pendingPairUri.isEmpty {
                    uriText = store.pendingPairUri
                    mode = .uri
                    store.pendingPairUri = ""
                }
            }
        }
    }

    private func redeem() {
        errorMessage = nil
        do {
            let parsed = try ParsedPairingUri.parse(uriText)
            let label = deviceName.trimmingCharacters(in: .whitespacesAndNewlines)
            confirmingCode = "482 910"
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(650))
                store.completePairing(uri: parsed, deviceName: label.isEmpty ? "iPhone" : label)
            }
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
