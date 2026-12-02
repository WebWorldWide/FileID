// Plain DTO records used inside command + event payloads. 1:1 mirror of the
// schema's `$defs` section. Records (immutable, init-only, value-equality)
// match Swift's struct semantics and Rust's #[derive(Debug, Clone)] structs.
//
// Property naming policy is CamelCase (configured in IpcCoder); fields whose
// wire names diverge from the C# default carry [JsonPropertyName] overrides
// (mostly the `*ID` and `*MB` / `*GB` style names — Swift Codable doesn't
// auto-camel-case those, so we don't either).

using System.Text.Json.Serialization;

namespace FileID.IpcSchema;

public sealed record HealthCheckResult(
    [property: JsonPropertyName("requestID")] string RequestId,
    int Pid);

/// <summary>One scanned location (schema 1.18.0). <c>Online</c> means the folder exists and is
/// not empty right now; an unplugged drive reads offline and its catalog rows are kept.</summary>
public sealed record LibraryRoot(
    long Id,
    string Path,
    string Display,
    string Kind,
    bool Enabled,
    bool Online,
    long FileCount,
    long TotalBytes,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? LastScanAt = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? LastStatus = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] bool? ReadOnly = null);

/// <summary>Reply to <c>listRoots</c>.</summary>
public sealed record RootsList(
    [property: JsonPropertyName("requestID")] string RequestId,
    IReadOnlyList<LibraryRoot> Roots);

/// <summary>Reply to <c>listModels</c>: curated and catalog models for this
/// platform with install state, hardware fit and any local benchmark.</summary>
public sealed record ModelCatalog(
    [property: JsonPropertyName("requestID")] string RequestId,
    double PhysicalMemoryGB,
    long AvailableMemoryMB,
    long VramMB,
    [property: JsonPropertyName("recommendedID"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? RecommendedId,
    IReadOnlyList<ModelCatalogItem> Models);

public sealed record ModelCatalogItem(
    string Id,
    string Name,
    string Family,
    string Upstream,
    string Role,
    string Format,
    string Quantization,
    string License,
    bool TermsRequired,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? ParametersBillion,
    long DownloadBytes,
    double EstimatedResidentGB,
    string Tier,
    string Status,
    bool Runnable,
    bool Installed,
    bool Fits,
    bool FitsNow,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] ModelBenchmark? Benchmark = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? TermsText = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] bool? TermsAccepted = null);

public sealed record BenchmarkProgress(
    [property: JsonPropertyName("requestID")] string RequestId,
    string ModelKind,
    string Phase,
    int Completed,
    int Total);

public sealed record BenchmarkResult(
    [property: JsonPropertyName("requestID")] string RequestId,
    string ModelKind,
    string Status,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? Message = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] ModelBenchmark? Benchmark = null);

public sealed record ModelBenchmark(
    string MeasuredAt,
    string Hardware,
    double LoadSeconds,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? PromptTokensPerSecond = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? GeneratedTokensPerSecond = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? SecondsPerImage = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? PeakResidentGB = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? JsonValidRate = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? ProbeAccuracy = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] IReadOnlyList<string>? TunedArguments = null);

public sealed record EngineInfo(
    string Version,
    int Pid,
    uint WorkerCap,
    [property: JsonPropertyName("physicalMemoryGB")] double PhysicalMemoryGB,
    HardwareInfo? Hardware = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? Engine = null);

public sealed record RestructureConfidenceCounts(ulong Auto, ulong Review, ulong Ask, ulong Unknown);

public sealed record RestructurePlan(
    string LibraryRoot,
    System.Collections.Generic.IReadOnlyList<RestructureMove> Moves,
    System.Collections.Generic.IReadOnlyList<RestructureCategoryCount> CategoryCounts,
    /// <summary>Engine-authoritative Anchor/Mixed/Junk counts. Null on
    /// plans from older engine builds that didn't compute it.</summary>
    FolderClassificationCounts? FolderClassifications = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingDefault)] ulong? TotalMoves = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingDefault)] RestructureConfidenceCounts? ConfidenceCounts = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingDefault)] bool Truncated = false,
    [property: JsonPropertyName("planID"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingDefault)] string? PlanId = null);

public sealed record RestructureCategoryCount(string Category, uint Count);

public sealed record FolderClassificationCounts(
    uint AnchorFolders,
    uint MixedFolders,
    uint JunkFolders);

public sealed record RestructureApplyResult(
    uint Applied,
    uint Failed,
    string? PrivilegeError = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingDefault)] bool Cancelled = false,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] ulong? Planned = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] ulong? Remaining = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? ShortcutUndoToken = null);

public sealed record BulkActionResult(
    string Action,
    uint Succeeded,
    uint Failed,
    System.Collections.Generic.IReadOnlyList<BulkActionItem> Messages,
    [property: JsonPropertyName("commandID"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? CommandId = null);

public sealed record BulkActionItem(
    [property: JsonPropertyName("fileID")] long? FileId,
    bool Ok,
    string? Message = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? Reason = null,
    [property: JsonPropertyName("operationID"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? OperationId = null);

public sealed record ClipTextEmbedding(
    [property: JsonPropertyName("queryID")] string QueryId,
    string Query,
    System.Collections.Generic.IReadOnlyList<float> Embedding);

public sealed record MergeSuggestion(
    [property: JsonPropertyName("sourcePersonID")] long SourcePersonId,
    [property: JsonPropertyName("destinationPersonID")] long DestinationPersonId,
    float Similarity,
    [property: JsonPropertyName("sourceAnchorFaceID")] long SourceAnchorFaceId,
    [property: JsonPropertyName("destinationAnchorFaceID")] long DestinationAnchorFaceId,
    long SourceMemberCount,
    long DestinationMemberCount);

public sealed record MergeSuggestions(
    System.Collections.Generic.IReadOnlyList<MergeSuggestion> Pairs);

/// <summary>
/// Hardware probe surfaced by the engine on startup. Settings → Performance
/// renders this so the user can see which acceleration path is in use and
/// which Performance Pack would unlock more throughput.
/// </summary>
public sealed record HardwareInfo(
    string GpuVendor,
    string? AdapterName,
    string ExecutionProvider,
    uint PhysicalCpuCores,
    bool CudaPackPresent,
    bool OpenvinoPackPresent,
    bool QnnPackPresent,
    string Recommendation,
    // adaptive-utilization diagnostics. All optional with sensible
    // defaults so an old engine talking to a new app still deserializes.
    uint PCores = 0,
    uint ECores = 0,
    uint LogicalCpuCores = 0,
    uint WorkerCap = 0,
    [property: JsonPropertyName("ramTotalMB")] ulong RamTotalMb = 0,
    [property: JsonPropertyName("ramAvailableMB")] ulong RamAvailableMb = 0,
    string MemoryTier = "",
    [property: JsonPropertyName("vramMB")] ulong VramMb = 0,
    bool NpuPresent = false,
    string PowerSource = "",
    byte? BatteryPercent = null,
    string ActiveProfile = "");

/// <summary>Payload of the `hardwareReprobed` event. Engine re-runs the
/// probe in response to `verifyCudaPack` (Settings → Performance "Verify
/// install") and emits this with the fresh hardware snapshot + a
/// diagnostics string explaining why the CUDA pack is absent.</summary>
public sealed record HardwareReprobed(
    HardwareInfo Hardware,
    string? Diagnostics);

public sealed record ScanProgress(
    [property: JsonPropertyName("sessionID")] string SessionId,
    ScanPhase Phase,
    ulong Total,
    ulong Discovered,
    ulong Processed,
    ulong Failed,
    double FilesPerSecond,
    double? EtaSeconds,
    [property: JsonPropertyName("residentMB")] ulong ResidentMb,
    [property: JsonPropertyName("availableMB")] ulong AvailableMb,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] ulong? PostScanOwed = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] ulong? PostScanDone = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? PostScanStep = null);

public sealed record FileDoneEvent(
    string Path,
    string Kind,
    double TotalMs,
    bool Failed,
    string? ErrorMessage,
    // Schema/Rust/Swift parity: the Rust + macOS DTOs carry skippedStages; the
    // Windows engine doesn't emit fileDone today, so this is contract hygiene
    // (a future fileDone with skippedStages no longer silently drops the field).
    IReadOnlyList<string>? SkippedStages = null);

public sealed record BatchSummary(
    uint BatchIndex,
    uint FilesInBatch,
    ulong ProcessedTotal,
    double WallSeconds,
    double FilesPerSecond,
    double Utilization,
    [property: JsonPropertyName("visionP50Ms")] double VisionP50Ms,
    [property: JsonPropertyName("visionP95Ms")] double VisionP95Ms,
    [property: JsonPropertyName("clipP50Ms")] double ClipP50Ms,
    [property: JsonPropertyName("clipP95Ms")] double ClipP95Ms,
    [property: JsonPropertyName("storeInsertP50Ms")] double StoreInsertP50Ms,
    [property: JsonPropertyName("storeInsertP95Ms")] double StoreInsertP95Ms,
    [property: JsonPropertyName("residentMB")] ulong ResidentMb,
    [property: JsonPropertyName("availableMB")] ulong AvailableMb);

public sealed record ScanComplete(
    [property: JsonPropertyName("sessionID")] string SessionId,
    ulong TotalFiles,
    ulong ProcessedFiles,
    ulong FailedFiles,
    double TotalSeconds);

public sealed record EngineError(
    string Kind,
    string Message,
    string? Path,
    string? ModelKind = null);

public sealed record LogLine(
    LogLevel Level,
    string Message);

public sealed record FaceClusteringResult(
    uint PersonCount,
    ulong FaceCount,
    ulong UnmatchedFaces,
    double DurationSeconds,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] ulong? DeferredFaces = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] long? ReviewQueued = null);

/// <summary>One pending face review suggestion (schema 1.23.0).</summary>
public sealed record FaceReviewItem(
    [property: JsonPropertyName("faceID")] long FaceId,
    [property: JsonPropertyName("fileID")] long FileId,
    string Path,
    string Bbox,
    [property: JsonPropertyName("personID")] long PersonId,
    string? PersonName,
    [property: JsonPropertyName("representativeFaceID")] long? RepresentativeFaceId,
    double Score,
    string Reason,
    [property: JsonPropertyName("runnerUpPersonID")] long? RunnerUpPersonId,
    string? RunnerUpName,
    double? RunnerUpScore,
    double CreatedAt,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] bool? LowQuality = null);

/// <summary>Two existing people who may be one (schema 1.25.0). PersonId is kept; OtherPersonId merges in.</summary>
public sealed record FaceMergeSuggestion(
    [property: JsonPropertyName("personID")] long PersonId,
    string? PersonName,
    [property: JsonPropertyName("representativeFaceID")] long? RepresentativeFaceId,
    long FaceCount,
    [property: JsonPropertyName("otherPersonID")] long OtherPersonId,
    string? OtherName,
    [property: JsonPropertyName("otherRepresentativeFaceID")] long? OtherRepresentativeFaceId,
    long OtherFaceCount,
    double Score,
    double CreatedAt);

/// <summary>A person whose faces form two well-separated groups (schema 1.25.0).</summary>
public sealed record FaceSplitSuggestion(
    [property: JsonPropertyName("personID")] long PersonId,
    string? PersonName,
    [property: JsonPropertyName("representativeFaceID")] long? RepresentativeFaceId,
    double Score,
    long KeepCount,
    long SplitCount,
    [property: JsonPropertyName("keepFaceIDs")] IReadOnlyList<long> KeepFaceIds,
    [property: JsonPropertyName("splitFaceIDs")] IReadOnlyList<long> SplitFaceIds,
    double CreatedAt);

/// <summary>The durable face refresh backlog for one model and processing version (schema 1.25.0).</summary>
public sealed record FaceRefreshStatus(
    string Model,
    string Processing,
    long Outdated,
    long Total,
    long Done,
    long Pending,
    long Missing,
    long Offline,
    long Failed,
    [property: JsonPropertyName("jobID"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? JobId = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? State = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? Progress = null);

/// <summary>Reply to listFaceReview, resolveFaceReview and undoFaceReview (schema 1.23.0; queues 1.25.0).</summary>
public sealed record FaceReviewPage(
    [property: JsonPropertyName("requestID")] string RequestId,
    string Action,
    string Status,
    string? Message,
    [property: JsonPropertyName("operationID")] string? OperationId,
    [property: JsonPropertyName("faceID")] long? FaceId,
    [property: JsonPropertyName("personID")] long? PersonId,
    long Total,
    long Offset,
    IReadOnlyList<FaceReviewItem> Items,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] string? Queue = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] IReadOnlyList<FaceMergeSuggestion>? Merges = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] IReadOnlyList<FaceSplitSuggestion>? Splits = null,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] FaceRefreshStatus? Refresh = null,
    [property: JsonPropertyName("otherPersonID"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] long? OtherPersonId = null,
    [property: JsonPropertyName("acceptedFaceIDs"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] IReadOnlyList<long>? AcceptedFaceIds = null,
    [property: JsonPropertyName("skippedFaceIDs"), JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] IReadOnlyList<long>? SkippedFaceIds = null);

public sealed record DeepAnalyzeStarting(
    string ModelKind,
    DeepAnalyzeStartingPhase Phase,
    string Message);

public sealed record DeepAnalyzeProgress(
    ulong Processed,
    ulong Total,
    double? EtaSeconds,
    string? CurrentPath,
    string ModelKind,
    /// <summary>Partial caption text accumulated as the VLM emits tokens.
    /// Engine throttles to 4 Hz. Null on non-token progress events.</summary>
    string? CurrentCaption = null);

public sealed record DeepAnalyzeFileDone(
    [property: JsonPropertyName("fileID")] long FileId,
    string Description,
    string? ProposedName,
    string ModelKind,
    [property: JsonPropertyName("inheritedFromFileID")] long? InheritedFromFileId = null);

public sealed record DeepAnalyzeComplete(
    ulong Processed,
    ulong Failed,
    double TotalSeconds,
    string ModelKind,
    bool Cancelled);

public sealed record ModelDownloadProgress(
    string ModelKind,
    double Fraction,
    string Message,
    ulong? BytesDone,
    ulong? TotalBytes);

public sealed record QueueState(
    QueuedJob? Running,
    IReadOnlyList<QueuedJob> Pending,
    double? TotalEtaSeconds);

public sealed record QueuedJob(
    string Id,
    JobCategory Category,
    string Title,
    double? EtaSeconds);

/// <summary>Reply to wipeLibrary. Ok is true when the engine truncated every
/// table in-process; Message carries the error when it couldn't.</summary>
public sealed record LibraryWiped(bool Ok, string? Message = null);

/// <summary>Payload of the `thumbnailGenerated` event. Engine renders a video
/// keyframe out-of-process and returns it as a base64-encoded 192px JPEG
/// (aspect-preserved, long side = 192). <c>ModifiedAt</c> is the file's
/// modified-unix time (f64 seconds) and is REQUIRED end-to-end because the
/// app's thumbnail cache key is (Path, ModifiedAt) — without it the written
/// thumbnail is never found. <c>Bytes</c> is a base64 string, NOT a byte
/// array.</summary>
public sealed record ThumbnailGenerated(
    string Path,
    double? ModifiedAt,
    string Bytes);
