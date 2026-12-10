# Sourced (bash) by every release build so shipped binaries name source files fileid/…, cargo/…, rustup/… or ~/…
# instead of the builder's absolute paths (Rust panic locations, file!(), C __FILE__). remap-paths.ps1 is the
# PowerShell twin; check_binary_privacy.py fails a binary that still carries such a path.
#
# Sets FILEID_REMAP_PAIRS (OLD=NEW prefixes, general to specific: rustc applies the last match) and
# FILEID_CARGO_REMAP, a value for `cargo build --config`. It adds target.'cfg(all())'.rustflags, which Cargo joins
# with the rustflags of .cargo/config.toml; RUSTFLAGS would replace them. Only builtins run here.

FILEID_REMAP_PAIRS=()
fileid_remap_add() {
    local prefix="${1%/}"
    [[ "$prefix" == /?* ]] && FILEID_REMAP_PAIRS+=("$prefix=$2")
    return 0
}
if [[ -n "${HOME:-}" ]]; then
    fileid_remap_add "$HOME" "~"
    fileid_remap_add "${RUSTUP_HOME:-$HOME/.rustup}" rustup
    fileid_remap_add "${CARGO_HOME:-$HOME/.cargo}" cargo
else
    fileid_remap_add "${RUSTUP_HOME:-}" rustup
    fileid_remap_add "${CARGO_HOME:-}" cargo
fi
fileid_remap_add "${CARGO_TARGET_DIR:-}" target
fileid_remap_source="${BASH_SOURCE[0]}"
[[ "$fileid_remap_source" == */* ]] || fileid_remap_source="./$fileid_remap_source"
fileid_remap_add "$(cd "${fileid_remap_source%/*}/../.." && pwd)" fileid

FILEID_CARGO_REMAP="target.'cfg(all())'.rustflags=["
for fileid_remap_pair in "${FILEID_REMAP_PAIRS[@]}"; do
    if [[ "$fileid_remap_pair" == *"'"* ]]; then
        echo "remap-paths.sh: cannot remap a path with a single quote: $fileid_remap_pair" >&2
        return 1
    fi
    FILEID_CARGO_REMAP+="'--remap-path-prefix=$fileid_remap_pair',"
done
FILEID_CARGO_REMAP+="]"
unset fileid_remap_source fileid_remap_pair
