// In-app downloader for the CLIP ViT-B/32 image and text encoders and BPE
// vocab, as pinned in shared/models/manifest.json — per-file streaming with
// up to 3 concurrent fetches.
import Foundation
import AppKit
import Darwin
import FileIDShared

@MainActor
@Observable
final class CLIPModelInstaller: ModelInstalling {

    static let shared = CLIPModelInstaller()

    typealias Status = ModelInstaller.Status

    private(set) var status: Status = .unknown
    /// On-disk presence of each required file, refreshed only on real disk
    /// transitions (appear / install / uninstall) via refreshStatus — never on
    /// download ticks. The Settings card reads this instead of calling
    /// FileManager.fileExists in its row builder, so an active download does not
    /// fire a stat() syscall on the main thread on every progress tick.
    private(set) var presentFilePaths: Set<String> = []
    /// True once the CLIP files are on disk, so the engine can embed search
    /// text — Library observes it to drop the keyword-only hint and re-run
    /// the active search.
    private(set) var textEncoderReady = false
    private var task: Task<Void, Never>?
    /// True only while a hub fetch is actively running. Progress ticks
    /// arrive as queued MainActor tasks and can be scheduled AFTER the
    /// catch arm wrote a terminal status — gate `publishFromTracker` on
    /// liveness so a stale tick can't resurrect a phantom "Downloading…"
    /// footer with a dead Cancel button.
    private var installing = false
    private var uninstalling = false

    private init() {}

    // MARK: - Required files

    static var requiredFiles: [URL] {
        let models = modelsRoot
        return [
            models.appendingPathComponent("mobileclip_image/clip_vitb32_image.onnx"),
            models.appendingPathComponent("clip_text/clip_text.onnx"),
            models.appendingPathComponent("clip_text/vocab.json"),
            models.appendingPathComponent("clip_text/merges.txt"),
        ]
    }

    static var modelsRoot: URL { AppSupportPath.models }

    static var modelDirectories: [URL] {
        [modelsRoot.appendingPathComponent("mobileclip_image", isDirectory: true),
         modelsRoot.appendingPathComponent("clip_text", isDirectory: true)]
    }

    static let approxDownloadBytes: Int64 = {
        let ids = Set(["clip_vitb32_image", "clip_vitb32_text", "clip_bpe_vocab", "clip_bpe_merges"])
        return ModelManifest.artifacts
            .filter { ids.contains($0.id) }
            .reduce(0) { $0 + $1.approxBytes }
    }()

    // MARK: - Status

    func markTextEncoderReady() {
        textEncoderReady = true
    }

    func refreshStatus() {
        recomputePresentFiles()
        var totalSize: Int64 = 0
        var firstMissing: String?
        for f in Self.requiredFiles where !presentFilePaths.contains(f.path) && firstMissing == nil {
            firstMissing = f.lastPathComponent
        }
        if firstMissing != nil {
            if status.inProgress, task != nil { return }
            if case .installFailed = status { return }
            status = .missing(reason: ModelInstaller.notDownloaded)
        } else {
            for dir in Self.modelDirectories { totalSize += ModelInstaller.diskSize(of: dir) }
            for file in Self.requiredFiles where !FileManager.default.fileExists(atPath: file.path) {
                if let other = ModelFileLayout.installedFile(file, in: Self.modelsRoot) { totalSize += ModelInstaller.diskSize(of: other) }
            }
            status = .installed(sizeBytes: totalSize)
        }
    }

    /// Refresh on-disk presence WITHOUT touching `status`. The partial-install
    /// failure paths (promote / verify / extract) leave some required files in
    /// the live tree but must keep their `.installFailed` status — calling
    /// refreshStatus() there would overwrite it with .missing/.installed, so they
    /// call this instead to keep the per-file Settings rows accurate.
    private func recomputePresentFiles() {
        var present: Set<String> = []
        for f in Self.requiredFiles where ModelFileLayout.installedFile(f, in: Self.modelsRoot) != nil {
            present.insert(f.path)
        }
        presentFilePaths = present
    }

    // MARK: - Install paths

    func install() {
        guard task == nil, !uninstalling else { return }
        task = Task { [weak self] in
            await AppSleepActivity.run(reason: "Install CLIP models") {
                await self?.runEngineInstall()
            }
            self?.task = nil
        }
    }

    func cancel() {
        task?.cancel()
    }

    func uninstall() async {
        guard (try? ReadOnlyLocations.requireWritable(Self.modelsRoot)) != nil else { status = .installFailed(ModelInstaller.protectedMessage); return }
        guard !uninstalling else { return }
        uninstalling = true
        defer { uninstalling = false }
        let activeTask = task
        activeTask?.cancel()
        await activeTask?.value
        task = nil
        for d in Self.modelDirectories {
            try? FileManager.default.removeItem(at: d)
        }
        for f in Self.requiredFiles {
            if let other = ModelFileLayout.alternate(of: f, in: Self.modelsRoot) { try? FileManager.default.removeItem(at: other) }
        }
        // Drop the readiness flag so Library re-shows the "reinstall CLIP" hint
        // and falls back to keyword-only search. (Install→Remove leaked it true.)
        textEncoderReady = false
        status = .unknown
        refreshStatus()
    }

    // MARK: - Implementation

    private func runEngineInstall() async {
        guard EngineModelInstall.active else {
            status = .installFailed(EngineModelInstall.notResponding)
            return
        }
        installing = true
        defer { installing = false }
        status = .downloading(fraction: 0, message: "Connecting…", bytesPerSecond: 0, etaSeconds: 0)
        let outcome = await EngineModelInstall.install(kinds: ["mobileclip_s2", "clip_text"], files: Self.requiredFiles) { [weak self] fraction, message in
            guard let self, self.installing else { return }
            self.status = .downloading(fraction: fraction, message: message, bytesPerSecond: 0, etaSeconds: 0)
        }
        switch outcome {
        case .finished:
            markTextEncoderReady()
            refreshStatus()
        case .cancelled:
            status = .missing(reason: "Cancelled.")
        case .failed(let message):
            status = .installFailed(message)
            recomputePresentFiles()
        }
    }
}
