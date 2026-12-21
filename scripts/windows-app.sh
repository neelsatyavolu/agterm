#!/bin/bash
# Builds agterm for Windows from this Mac: a 64-bit Windows (x86_64-pc-windows-gnu) release
# build with mingw-w64. Writes .build/windows/agterm/ (agterm.exe, agterm-exec.exe and the mcp
# folder with the consult and memory servers), copies agterm.exe to .build/windows/agterm.exe,
# and zips the folder as .build/windows/agterm-windows.zip.
set -euo pipefail

cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu

if ! rustup target list --installed | grep -qx "$target"; then
    rustup target add "$target"
fi
if ! command -v x86_64-w64-mingw32-gcc >/dev/null; then
    echo "windows-app: installing mingw-w64 (the Windows C toolchain)…" >&2
    brew install mingw-w64
fi

(
    cd windows
    CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
    AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
    WINDRES=x86_64-w64-mingw32-windres \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
        cargo build --release --target "$target" --bins
)

out=.build/windows/agterm
rm -rf "$out"
mkdir -p "$out/mcp"
cp "windows/target/$target/release/agterm.exe" "windows/target/$target/release/agterm-exec.exe" "$out/"
cp Resources/mcp/agmux-consult-mcp.bundle.mjs "$out/mcp/"
if [ -f Resources/mcp/agmux-memory-mcp.bundle.mjs ]; then
    cp Resources/mcp/agmux-memory-mcp.bundle.mjs "$out/mcp/"
fi
cp Resources/mcp/LICENSE "$out/mcp/" 2>/dev/null || true
cp windows/assets/fonts/JetBrainsMono-OFL.txt "$out/"
cp "$out/agterm.exe" .build/windows/agterm.exe
(cd .build/windows && rm -f agterm-windows.zip && zip -qr agterm-windows.zip agterm)
ls -lh .build/windows/agterm.exe .build/windows/agterm-windows.zip
