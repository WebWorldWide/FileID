#!/bin/sh
# Places the PDF and video crates, which live on their own branches, under vendor/ (ignored by git).
set -e
repo="$(git rev-parse --show-toplevel)"
dest="$repo/shared/bench/vendor"
mkdir -p "$dest"
for pair in "own-pdf fileid-pdf" "own-video fileid-video"; do
  set -- $pair
  rm -rf "$dest/$2"
  git -C "$repo" archive "origin/agent/$1" "shared/crates/$2" | tar -x -C "$dest" --strip-components=3
done
