# PairSync

PairSync is a Windows desktop app for syncing a folder between two PCs on the same local network. Compare changes before transferring files, or choose one PC as the source for a one-way replacement. Files travel directly between the two PCs over an encrypted connection.

## Screenshots

| Folder comparison · Dark CRT | Transfer progress · Light |
| --- | --- |
| [![Reviewing files to copy or recycle](docs/screenshots/compare.png)](docs/screenshots/compare.png) | [![Transferring assets/banner.png at 72%](docs/screenshots/transfer.png)](docs/screenshots/transfer.png) |

*Captured with sample data. Click either screenshot to view it at full size.*

## First sync

The interface is in Russian. For a first run, try two test folders with a few files each.

1. Open PairSync on both PCs. On one PC, find the other device and click **Connect** (Подключиться).
2. Compare the pairing codes on both screens. If they match, click **Accept** (Принять) on the receiving PC. Cancel if they differ.
3. On each PC, click **Choose folder** (Выбрать папку) and select the local folder. **Hidden files and .env files are included.** Check both folders for secrets before continuing.
4. On the PC that initiated the connection, choose a sync mode. For a two-way sync, review newer versions and decide whether to copy or delete files found on only one PC.
5. Review the proposed changes and confirm. For a full replacement, follow the additional confirmation prompts. Keep both apps open until the transfer finishes.

## Choosing a sync mode

| Mode | What happens |
| --- | --- |
| By modification date (Синхронизировать по дате изменений) | The newer version of each shared file wins. Equal timestamps count as unchanged, even if the contents differ. |
| Use this PC (Взять всё с этого ПК) | Replace the folder on the other PC using this PC as the source. |
| Use the other PC (Взять всё со второго ПК) | Replace the folder on this PC using the other PC as the source. |

Check both system clocks before syncing by date. PairSync does not merge edits within a file.

**Full replacement can remove files that exist only on the destination.** The source stays unchanged. PairSync moves the previous destination folder to the Recycle Bin and preserves local exclusions. Back up important files before replacing a folder.

### Exclusions

PairSync skips `node_modules`, `.venv`, `__pycache__`, `dist`, and `build`. It also skips `.git` by default. To transfer Git metadata during a date-based sync, enable **Разрешить перенос .git целиком** on both PCs. Only use this option with a trusted repository. Full replacement always skips `.git`.

## Build from source

For the Windows x64 GNU build, install Rust with rustup and make sure MSYS2's `windres.exe` is on your PATH. Run these commands in PowerShell from the repository root.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
cargo +stable-x86_64-pc-windows-gnu build --release --locked
.\target\release\pairsync.exe
```

Run the tests with the same toolchain.

```powershell
cargo +stable-x86_64-pc-windows-gnu test --locked
```

## Troubleshooting discovery

If a PC is missing from the device list, check that both PCs are on the same local network and that the network allows devices to communicate with each other. PairSync uses UDP port 45873 for discovery and a dynamically assigned TCP port for transfers. Check that Windows Firewall allows PairSync on your private network.
