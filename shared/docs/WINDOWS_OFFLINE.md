# FileID offline Windows x64 build

This is an unsigned local evaluation package. It can include the managed and native Windows runtimes, a FileID-owned inference backend, the Qwen3-VL 4B model and the scan and search models in one directory. End users extract the full ZIP to a local NTFS directory and launch FileID.exe. Keep the files together. No separate Python, Rust, Ollama or model server installation is required. The build machine needs the normal FileID Windows development tools.

## Build and verify

1. Restore the x64 WinUI dependencies from the locked files using the normal Windows build. Choose a new staging destination. Locate the x64 Microsoft.VC143.CRT folder under the Visual Studio redistributable installation. Verify that the distribution channel may carry all third-party payloads before publishing.
2. Build the release engine in the Windows engine directory. For an embedded-only test use the following PowerShell commands.

```powershell
. ../../../../shared/scripts/remap-paths.ps1
cargo build --locked --release --features embedded-llm-only --target x86_64-pc-windows-msvc --config $FileIDCargoRemap --bin FileIDEngine --example model_bench
```

3. From the repository root run the following, supplying local paths. The source model directory must have the pinned CLIP image and text encoders, RAM++, BGE and Qwen3-VL 4B curated files installed through FileID. No model is fetched by the packaging script.

```powershell
pwsh -NoProfile -File platforms/windows/build/publish-offline.ps1 -Destination $newFolder -EnginePath $engineExe -MsvcCrtPath $crtFolder -StarterModelsPath $installedModels
```

4. On an NTFS build volume, choose a new ZIP filename outside the fresh stage. The helper compares the staged icon to the Windows source icon, checks that every resolution is present in FileID.exe, verifies every ZIP64 entry and writes a sibling SHA-256 file. It refuses to overwrite either file.

```powershell
python -B shared/scripts/test_embedded_inference.py (Join-Path $newFolder 'FileIDEngine.exe')
if ($LASTEXITCODE) { throw "Embedded CPU test failed" }
python -B shared/scripts/archive_offline_windows.py $newFolder $archivePath --embedded-only
```

5. On a clean x64 test machine disconnect networking, extract to a fresh folder and start FileID. Exercise the scan, tags, search, individual descriptions and Chat before approving an offline release. Test with and without Vulkan. No clean machine certification is implied by a local smoke test.

The `embedded-llm-only` feature implies `own-llm` and disables external inference executables, including explicit overrides, installed models directories and application bundles. CPU-only operation checks the model provenance without requiring a server executable fingerprint. The feature also prevents registering llama.cpp DLL directories on startup. Unsupported model families, audio requests that need the external runtime and llama.cpp tuning are unavailable. Use the starter Qwen3-VL model. This build does not support Inkling.

The CPU smoke test uses a generated image, an isolated catalog and unavailable CLI/server paths. It requires a nonempty caption and no rename proposal. On Linux pass `--models /path/to/Models` to the same script. The archive guard separately checks the embedded engine marker, starter weights and absence of external inference payloads. The marker is a packaging check only. Both checks are required for this variant.

The optional compatibility build uses the standard engine with `-IncludeRuntimeBundles -RuntimeBundlesPath $verifiedRuntimeDirectory` to ship the pinned llama.cpp runtime. Without that runtime, use only the in-process model families covered by the engine. Standalone installer and Store builds keep their existing behavior.

## Contents and boundaries

- The stage includes .NET, Windows App SDK, Visual C++ runtime libraries and native application assets. Windows and device drivers remain system dependencies.
- The bundled starter contains 11 reviewed files. The packager verifies each copied file against the manifest before publishing the folder. The receipt at Models/OFFLINE-MODELS.json records source, revision, license, byte count and digest. The engine independently checks required files before activating each bundled model.
- User downloads, catalog data and settings stay separate from the app directory. An explicit FILEID_MODELS_DIR selects the configured store instead. Remove the override in a disposable test process to exercise the adjacent Models directory. A partial or mismatched bundle falls back to the user store. A failed check must never repair the app directory in place.
- Face grouping, models with terms requiring consent and other optional models are excluded from the starter. Additional downloads are user-initiated. Avoid putting private models, app data, browser previews, test fixtures or credentials in a build.
- A static privacy check flags known markers and absolute build paths. It cannot substitute for network monitoring. Keep signing, licensing, isolated-machine startup, accessibility, installation and upgrade acceptance open until tested.
