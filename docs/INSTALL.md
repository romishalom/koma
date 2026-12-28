# Installing Koma VM & CLI

This guide explains how to install the **Koma** virtual machine and CLI (`koma-vm`) from the release archives or build from source with Cargo.

---

## Option 1: Install from Release Archives

Download the archive and matching `.sha256` file (or `SHA256SUMS`) for your platform from the GitHub Release assets. Files follow the `koma-<version>-<arch>-<platform>.<tar.gc|zip>` naming scheme.

### Verify Checksums (Optional)

**Linux & macOS:**

```bash
sha256sum -c koma-<version>-<arch>-<platform>.<tar.gz|zip>.sha256
```

*(On macOS, you can also run `shasum -a 256 -c koma-<version>-<arch>-macos.tar.gz.sha256`.)*

**Windows (PowerShell):**

```powershell
$expected = (Get-Content .\koma-<version>-<arch>-windows.zip.sha256).Split(" ", [System.StringSplitOptions]::RemoveEmptyEntries)[0]
$actual = (Get-FileHash .\koma-<version>-<arch>-windows.zip -Algorithm SHA256).Hash
if ($actual -ne $expected) { throw "Checksum mismatch!" }
```

### Linux & macOS Installation

```bash
tar -xzf koma-<version>-<arch>-<linux|macos>.tar.gz
sudo mv koma-vm /usr/local/bin/
chmod +x /usr/local/bin/koma
koma-vm --help
```

### Windows (PowerShell) Installation

```powershell
Expand-Archive .\koma-<version>-<arch>-windows.zip -DestinationPath .\koma-<version>
Move-Item .\koma-<version>\koma.exe "$env:LOCALAPPDATA\Programs\Koma\koma.exe" -Force
```

Add `%LOCALAPPDATA%\Programs\Koma` to your user `PATH` if it is not already listed, then verify in a new terminal:

```powershell
koma --help
```

---

## Option 2: Build from Source with Cargo

Requires a Rust toolchain (edition `2021`).

```bash
git clone https://github.com/romishalom/koma
cd koma
git checkout main
cargo build --release
```

The compiled binary is written to:

- **Linux / macOS:** `target/release/koma`
- **Windows:** `target\release\koma.exe`

Optionally install it into `~/.cargo/bin` (ensure `~/.cargo/bin` is on your `PATH`):

```bash
cargo install --path .
```

---

## Verify Installation & Run a Sample

Run the integration test suite (when building from source):

```bash
cargo test
```

Execute an assembly (`.kasm`) or bytecode (`.kbc`) file, inspect disassembly, or check GC stats:

```bash
koma examples/order_pricing.kasm --stats
koma examples/order_pricing.kasm --out-kbc order_pricing.kbc --no-run
koma order_pricing.kbc --disasm
```

For full details on `.kbc`, `.kasm`, and CLI options, see [`SPEC.md`](./SPEC.md) and [`KASM-SPEC.md`](./KASM-SPEC.md).