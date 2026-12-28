# Third-Party Notices & Open-Source Attribution

Vectra's own source code in this repository is licensed under the **MIT License** (see `LICENSE`).

Vectra integrates or distributes certain independent third-party components under their own respective licenses. None of the GPL-licensed source code below is copied into, merged with, or statically/dynamically linked into Vectra's MIT-licensed modules.

---

## 1. Independent External Proxy Core

### Mihomo (MetaCubeX)
- **Role**: Independent external proxy engine process communicating with Vectra exclusively over local loopback HTTP/WebSocket APIs.
- **License**: GNU General Public License v3.0 (GPL-3.0) — full license text bundled at `licenses/GPL-3.0.txt`.
- **Pinned Official Release**: `v1.19.36` (`mihomo-windows-amd64-compatible-v1.19.36.zip`)
- **Official Zip SHA-256**: `db4f54de11ebc2e8dcfeb1fe5bee722a4cdcafe66c5f79fc652a55ad98911609`
- **Extracted Binary SHA-256**: `b52a72e207ada0074425e75e7bdf8c0cfdf30d5db507a6d9bc52acd7efa1a74b`
- **Upstream Repository & Corresponding Source Code**: https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.36
- **Distribution Notice**:
  - Vectra uses only unmodified official upstream releases of the binary stored inside Vectra's private user data directory (`%APPDATA%\app.vectra.proxy\core\mihomo.exe`).
  - Full GPL-3.0 license text is included in `licenses/GPL-3.0.txt`.
  - Users can obtain the exact corresponding source code from the upstream release tag above, and Vectra imposes no technical restriction preventing users from replacing the external core binary.
- **Naming Notice**: Vectra is an independent project and is not affiliated with or endorsed by MetaCubeX. In accordance with upstream downstream naming guidelines, Vectra's brand, repository (`vectra-proxy`), and product identifiers do not contain the upstream core's name.

---

## 2. Optional Windows TUN Driver Library

### Wintun (WireGuard LLC)
- **Role**: Official signed Windows Layer-3 TUN driver library (`wintun.dll`), used solely through its public C API by the external proxy core when TUN mode is enabled.
- **Pinned Official Release**: `0.14.1` (`wintun-0.14.1.zip`, `bin/amd64/wintun.dll`)
- **Official Zip SHA-256**: `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`
- **License**: WireGuard Prebuilt Binary Distribution License (`licenses/WINTUN-LICENSE.txt`)
- **Upstream Website**: https://www.wintun.net/
- **Distribution Notice**: Only unmodified official signed binaries from WireGuard LLC are used, verified by SHA-256 before installation.

---

## 3. Core Frameworks & Libraries (MIT / Apache-2.0 / ISC / Public Domain)

A complete automated license inventory for all Rust crates and npm/pnpm packages will be maintained and verified prior to every release (see `docs/DEPENDENCIES_AND_LICENSES.md`):

- **Tauri 2** & official Tauri plugins — MIT / Apache-2.0
- **Vue 3**, **Vue Router**, **Pinia**, **Vite**, **Tailwind CSS** — MIT
- **Lucide Icons** (`lucide-vue-next`) — ISC
- **SQLite** (via `rusqlite` bundled) — Public Domain / MIT
- **Tokio**, **Reqwest**, **Serde**, **windows-sys**, **Tracing** — MIT / Apache-2.0
