# Fingerprint

A small native Windows fingerprint manager built with Rust and [Rune](https://github.com/anomalyco/rune), with a simple desktop interface for Windows Biometric Framework readers.

## What it does

- Lists system-pool fingerprint readers and enrolled slots.
- Identifies a finger once or continuously and shows its name and slot.
- Adds a fingerprint under a unique local name, choosing the first free WinBio slot for an unspecified finger (245–254).
- Renames local labels or deletes a fingerprint after explicit confirmation.

Local names live in `%LOCALAPPDATA%\fingerprint\labels.json`. The app never reads raw fingerprint data. Actual enrollment and deletion use the Windows account's WinBio system pool.

## Run

On Windows 10/11 x64, download `fingerprint-windows-x64.exe` from the
[latest release](https://github.com/rozsazoltan/fingerprint/releases/latest)
and open it directly. No installer, terminal or Rust toolchain is required.
Use a Windows-compatible fingerprint reader. Local labels and update settings
stay in your Windows profile, not beside the executable.

If you already use [bin](https://github.com/marcosnils/bin), you can instead
select the Windows executable explicitly:

```powershell
bin install --name fingerprint-windows-x64.exe github.com/rozsazoltan/fingerprint
```

### Build from source

Requires Rust and the Visual Studio C++ build tools.

```powershell
cargo run --release
```

Try it without hardware:

```powershell
$env:FINGERPRINT_DEMO = "1"
cargo run --release
```

Some readers expose device-specific slot numbers or drivers that Windows Biometric Framework cannot use. Use the hardware reader's own software if it is unsupported here.

## Releases

Run **Actions → Release → Run workflow** on `master`. The workflow uses UTC
`vYYYY.M.N` tags, starting at `0` each month and incrementing the highest
monthly revision. It tests and builds before committing `Cargo.toml` and
`Cargo.lock` and creating the tag. The workflow token needs permission to
write to `master` and create tags.

Alternatively, run `./scripts/calver.ps1 -Prepare` in PowerShell 7, commit
both Cargo files, and push the matching tag (for example `v2026.1.0`).
Pushing a `v*` tag validates both files without bumping the version.

Each GitHub Release includes `fingerprint-windows-x64.exe` and its `.sha256`
file. Compare the digest with `Get-FileHash .\fingerprint-windows-x64.exe`.

## In-app updates

On Windows x64, Fingerprint checks the latest GitHub Release in the background
on the first launch of each local day. A failed request counts for that day.
The **Check for updates** icon allows two additional checks per launch.
Hover over it to see how many checks remain. The app stores
the day and the last available version in `%LOCALAPPDATA%\fingerprint`.
Demo mode stays offline.

**Update and restart** downloads the portable executable using Windows'
`curl.exe`, verifies its SHA-256 against the release checksum and waits for
reader operations to finish. The app folder must be writable. The previous
executable stays in a `fingerprint-backup-*` folder beside the app. If Windows
cannot launch the replacement, Fingerprint attempts to restore the previous
executable. The checksum protects against corruption, not a compromised release.

## License

AGPL-3.0-or-later. See [LICENSE](LICENSE).
