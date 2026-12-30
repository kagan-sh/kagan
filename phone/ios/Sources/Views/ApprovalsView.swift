import SwiftUI

struct ApprovalsView: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette

    var body: some View {
        ScrollView {
            if store.approvals.isEmpty {
                VStack(spacing: 10) {
                    Image(systemName: "checkmark.shield")
                        .font(.system(size: 32, weight: .light))
                        .foregroundStyle(palette.muted)
                    Text("Nothing waiting on you.")
                        .font(.subheadline)
                        .foregroundStyle(palette.muted)
                }
                .frame(maxWidth: .infinity)
                .padding(.top, 96)
            } else {
                VStack(spacing: 12) {
                    ForEach(store.approvals) { item in
                        VStack(alignment: .leading, spacing: 10) {
                            HStack {
                                Text(item.threadTitle)
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(palette.ink)
                                Spacer()
                                Text(item.scope)
                                    .font(.caption.monospaced())
                                    .foregroundStyle(palette.muted)
                            }
                            Text(item.command)
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.ink)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(10)
                                .background(palette.surface, in: RoundedRectangle(cornerRadius: 8))
                            if let caution = item.caution {
                                Text(caution)
                                    .font(.caption)
                                    .foregroundStyle(palette.needs)
                            }
                            HStack(spacing: 8) {
                                Button {
                                    store.resolveApproval(id: item.id, allow: false)
                                } label: {
                                    Text("Deny")
                                        .font(.subheadline.weight(.semibold))
                                        .frame(maxWidth: .infinity)
                                        .frame(height: 44)
                                        .overlay(RoundedRectangle(cornerRadius: 10).stroke(palette.line, lineWidth: 1))
                                        .foregroundStyle(palette.muted)
                                }
                                Button {
                                    store.resolveApproval(id: item.id, allow: true)
                                } label: {
                                    Text("Allow")
                                        .font(.subheadline.weight(.semibold))
                                        .frame(maxWidth: .infinity)
                                        .frame(height: 44)
                                        .background(palette.accent, in: RoundedRectangle(cornerRadius: 10))
                                        .foregroundStyle(palette.primaryForeground)
                                }
                            }
                        }
                        .padding(14)
                        .background(palette.raised, in: RoundedRectangle(cornerRadius: 12))
                        .overlay(RoundedRectangle(cornerRadius: 12).stroke(palette.needs.opacity(0.45), lineWidth: 1))
                    }
                }
                .padding(14)
            }
        }
        .background(palette.sky.ignoresSafeArea())
        .navigationTitle("Approvals")
        .navigationBarTitleDisplayMode(.inline)
    }
}
