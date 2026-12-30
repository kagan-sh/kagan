import SwiftUI

struct HostSettingsView: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                activeHostCard

                VStack(alignment: .leading, spacing: 10) {
                    sectionHeader("Appearance")
                    Picker("Mode", selection: $store.appearanceMode) {
                        ForEach(KaganAppearanceMode.allCases) { mode in
                            Text(mode.label).tag(mode)
                        }
                    }
                    .pickerStyle(.segmented)
                    .padding(.horizontal, 14)

                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                        ForEach(KaganThemeId.allCases) { theme in
                            let selected = store.themeId == theme
                            Button {
                                store.themeId = theme
                            } label: {
                                VStack(alignment: .leading, spacing: 8) {
                                    Text(theme.label)
                                        .font(.caption.weight(.medium))
                                        .foregroundStyle(palette.ink)
                                    HStack(spacing: 4) {
                                        ForEach(Array(theme.darkSwatches.enumerated()), id: \.offset) { _, color in
                                            RoundedRectangle(cornerRadius: 3)
                                                .fill(color)
                                                .frame(width: 14, height: 14)
                                                .overlay(RoundedRectangle(cornerRadius: 3).stroke(palette.line, lineWidth: 0.5))
                                        }
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(10)
                                .background(selected ? palette.raised : palette.surface, in: RoundedRectangle(cornerRadius: 10))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 10)
                                        .stroke(selected ? palette.accent : palette.line, lineWidth: 1)
                                )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 14)
                }

                VStack(alignment: .leading, spacing: 0) {
                    sectionHeader("Saved hosts")
                    ForEach(store.hosts) { host in
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(host.name)
                                    .font(.subheadline)
                                    .foregroundStyle(palette.ink)
                                Text("\(host.transport) · \(host.endpoint)")
                                    .font(.caption.monospaced())
                                    .foregroundStyle(palette.muted)
                            }
                            Spacer()
                            if host.id == store.activeHostId {
                                Text("Connected")
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(palette.added)
                            } else {
                                Button("Switch") {
                                    store.activeHostId = host.id
                                    store.linkState = .connected(latencyMs: 14, transport: host.transport)
                                }
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(palette.accent)
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 12)
                        Divider().overlay(palette.line)
                    }
                }

                VStack(alignment: .leading, spacing: 0) {
                    sectionHeader("Paired devices on \(store.activeHost.name)")
                    ForEach(store.devices) { device in
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(device.name)
                                    .font(.subheadline)
                                    .foregroundStyle(device.revoked ? palette.disabledInk : palette.ink)
                                Text(device.detail)
                                    .font(.caption)
                                    .foregroundStyle(palette.muted)
                            }
                            Spacer()
                            if device.isCurrentDevice {
                                Text("Active")
                                    .font(.caption.monospaced())
                                    .foregroundStyle(palette.disabledInk)
                            } else if device.revoked {
                                Text("Revoked")
                                    .font(.caption.monospaced())
                                    .foregroundStyle(palette.failed)
                            } else {
                                Button("Revoke") {
                                    store.revokeDevice(device.id)
                                }
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(palette.failed)
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 12)
                        Divider().overlay(palette.line)
                    }
                }

                Button {
                    store.showPairSheet = true
                } label: {
                    Text("Pair another host…")
                        .font(.subheadline.weight(.semibold))
                        .frame(maxWidth: .infinity)
                        .frame(height: 44)
                        .background(palette.surface, in: RoundedRectangle(cornerRadius: 10))
                        .overlay(RoundedRectangle(cornerRadius: 10).stroke(palette.line, lineWidth: 1))
                        .foregroundStyle(palette.ink)
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 24)
            }
            .padding(.top, 12)
        }
        .background(palette.sky.ignoresSafeArea())
        .navigationTitle("Host")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    store.showPairSheet = true
                } label: {
                    Image(systemName: "plus")
                        .foregroundStyle(palette.accent)
                }
            }
        }
    }

    private var activeHostCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Circle().fill(palette.added).frame(width: 7, height: 7)
                Text(store.activeHost.name)
                    .font(.headline)
                    .foregroundStyle(palette.ink)
                Spacer()
                Text("11 ms · \(store.activeHost.transport)")
                    .font(.caption.monospaced())
                    .foregroundStyle(palette.added)
            }
            kvRow("Endpoint", store.activeHost.endpoint)
            kvRow("Encryption", "Noise IK · \(store.activeHost.fingerprint)")
            kvRow("Host-owned", "SQLite · \(store.activeHost.activePlugins) plugins active")
        }
        .padding(14)
        .background(palette.raised, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(palette.line, lineWidth: 0.75))
        .padding(.horizontal, 14)
    }

    private func kvRow(_ key: String, _ value: String) -> some View {
        HStack {
            Text(key)
                .font(.caption)
                .foregroundStyle(palette.muted)
            Spacer()
            Text(value)
                .font(.caption.monospaced())
                .foregroundStyle(palette.ink)
        }
    }

    private func sectionHeader(_ title: String) -> some View {
        Text(title)
            .font(.caption.weight(.medium))
            .foregroundStyle(palette.muted)
            .padding(.horizontal, 14)
            .padding(.bottom, 4)
    }
}
