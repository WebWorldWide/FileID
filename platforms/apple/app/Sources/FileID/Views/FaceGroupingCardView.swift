import SwiftUI
import FileIDShared

/// The opt-in card for face grouping, shown on the People page and in Settings. The face models install only after the
/// user confirms the note, and removing them also deletes the face data they made.
struct FaceGroupingCardView: View {
    let engine: EngineClient
    var onRemoved: () -> Void = {}
    @State private var face = ModelInstaller.face
    @State private var mesh = ModelInstaller.faceMesh
    @State private var confirmInstall = false
    @State private var confirmRemove = false
    @State private var working = false
    @State private var problem: String?
    @Environment(\.helperDown) private var helperDown

    private var status: FaceGroupingStatus? { engine.faceGrouping }
    private var card: FaceGroupingCard {
        FaceGroupingCard.resolve(
            installed: face.status.isInstalled,
            accepted: status?.accepted,
            installing: face.status.inProgress || mesh.status.inProgress)
    }
    private var sizeLabel: String {
        ModelSize.label(status?.downloadBytes ?? face.spec.approxBytes + mesh.spec.approxBytes)
    }

    var body: some View {
        Panel {
            PanelHeader(FaceGroupingText.title) {
                MetaText(headerDetail, size: 11)
            }
            VStack(alignment: .leading, spacing: 10) {
                Text(FaceGroupingText.summary).font(Theme.Font.body(15, .semibold)).foregroundStyle(Theme.text1)
                Text(status?.note ?? "")
                    .font(Theme.Font.body(13.5)).foregroundStyle(Theme.text2)
                    .fixedSize(horizontal: false, vertical: true)
                progressRow
                if let problem { MetaText(problem, color: Theme.danger, size: 11) }
            }
            .padding(14)
            PanelFooter {
                MetaText(footerNote, size: 11)
                Spacer()
                actions
            }
        }
        .onAppear {
            face.refreshStatus()
            mesh.refreshStatus()
            engine.refreshFaceGrouping()
        }
        .alert(FaceGroupingText.title, isPresented: $confirmInstall) {
            Button("Cancel", role: .cancel) {}
            Button("Download and agree") { agreeAndInstall() }
        } message: {
            Text(status?.note ?? "")
        }
        .confirmationDialog(FaceGroupingText.removeTitle, isPresented: $confirmRemove, titleVisibility: .visible) {
            Button("Remove", role: .destructive) { remove() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(FaceGroupingText.removeMessage)
        }
    }

    private var headerDetail: String {
        switch card {
        case .offer: "Off"
        case .installing: "Downloading"
        case .ready: "On"
        case .choose: "On · your choice"
        }
    }

    private var footerNote: String {
        switch card {
        case .offer, .installing: "Downloads once (about \(sizeLabel)), then works offline. It runs on this Mac; your photos never leave it."
        case .ready: "Runs on this Mac. Remove it any time; that also deletes the face data it made."
        case .choose: FaceGroupingText.existingUsersMessage
        }
    }

    @ViewBuilder
    private var progressRow: some View {
        if case .downloading(let fraction, let message, _, _) = face.status {
            VStack(alignment: .leading, spacing: 6) {
                GrainProgressBar(progress: fraction, tone: .gold)
                MetaText(message, size: 11)
            }
        } else if let reason = installFailure {
            MetaText(reason, color: Theme.danger, size: 11)
        }
    }

    private var installFailure: String? {
        for installer in [face, mesh] { if case .installFailed(let why) = installer.status { return why } }
        return nil
    }

    @ViewBuilder
    private var actions: some View {
        switch card {
        case .offer:
            Button { confirmInstall = true } label: { Label("Download and agree", systemImage: "arrow.down") }
                .buttonStyle(DSPrimaryButtonStyle(height: 28))
                .disabled(helperDown || status == nil || working)
                .help(helperDown ? HelperGate.downloadsUnavailableNote : "")
        case .installing:
            Button("Cancel") { face.cancel(); mesh.cancel() }.buttonStyle(DSSecondaryButtonStyle(height: 28))
        case .ready:
            Button("Remove face grouping") { confirmRemove = true }
                .buttonStyle(DSGhostButtonStyle(color: Theme.danger))
                .disabled(working)
        case .choose:
            HStack(spacing: 8) {
                Button("Remove face data") { confirmRemove = true }
                    .buttonStyle(DSSecondaryButtonStyle(height: 28))
                    .disabled(working)
                Button("Keep") { keep() }
                    .buttonStyle(DSPrimaryButtonStyle(height: 28))
                    .disabled(working)
            }
        }
    }

    private func agreeAndInstall() {
        working = true
        problem = nil
        Task {
            defer { working = false }
            guard await engine.acceptFaceGrouping() else {
                problem = "FileID couldn’t save your choice, so nothing was downloaded. Try again."
                return
            }
            face.install()
            mesh.install()
        }
    }

    private func keep() {
        working = true
        Task {
            defer { working = false }
            if !(await engine.acceptFaceGrouping()) { problem = "FileID couldn’t save your choice. Try again." }
        }
    }

    private func remove() {
        working = true
        problem = nil
        Task {
            defer { working = false }
            let reply = await engine.removeFaceGrouping()
            face.refreshStatus()
            mesh.refreshStatus()
            if reply?.status == "ok" { onRemoved() } else { problem = reply?.message ?? "FileID couldn’t remove face grouping. Try again." }
        }
    }
}

/// Once per install made before face grouping was opt-in: shows the note and asks to keep or remove the face data.
struct FaceGroupingExistingUserPrompt: ViewModifier {
    let engine: EngineClient
    @State private var show = false
    @State private var asked = false

    private var isReady: Bool { if case .ready = engine.state { true } else { false } }

    func body(content: Content) -> some View {
        content
            .task(id: isReady) { if isReady { engine.refreshFaceGrouping() } }
            .onChange(of: engine.faceGrouping) { _, status in
                guard !asked, let status, status.installed, !status.accepted else { return }
                asked = true
                show = true
            }
            .alert(FaceGroupingText.title, isPresented: $show) {
                Button("Remove face data", role: .destructive) {
                    Task {
                        _ = await engine.removeFaceGrouping()
                        ModelInstaller.face.refreshStatus()
                        ModelInstaller.faceMesh.refreshStatus()
                    }
                }
                Button("Keep") { Task { _ = await engine.acceptFaceGrouping() } }
            } message: {
                Text((engine.faceGrouping?.note ?? "") + "\n\n" + FaceGroupingText.existingUsersMessage + " Remove face data deletes the face models and everything made from them.")
            }
    }
}

extension View {
    func faceGroupingExistingUserPrompt(engine: EngineClient) -> some View {
        modifier(FaceGroupingExistingUserPrompt(engine: engine))
    }
}
