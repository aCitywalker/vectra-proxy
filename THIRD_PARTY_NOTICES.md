# Third-Party Notices & Open-Source Attribution

Vectra's own source code in this repository is licensed under the **MIT License** (see `LICENSE`).

Vectra integrates or distributes certain independent third-party components under their own respective licenses. None of the GPL-licensed source code below is copied into, merged with, or statically/dynamically linked into Vectra's MIT-licensed modules.

---

## 1. Independent External Proxy Core

### Mihomo (MetaCubeX)
- **Role**: Independent external proxy engine process communicating with Vectra exclusively over local loopback HTTP/WebSocket APIs.
- **License**: GNU General Public License v3.0 (GPL-3.0)
- **Upstream Repository & Source Code**: https://github.com/MetaCubeX/mihomo
- **Distribution Notice**:
  - Vectra distributes only unmodified official upstream releases of the binary (planned integration in Phase 3; exact version and SHA-256 checksum will be recorded here and in release artifacts upon bundling).
  - Full GPL-3.0 license text will be bundled alongside any distributed binary (`licenses/GPL-3.0.txt`).
  - Users are free to obtain the exact corresponding source code from the upstream repository tag matching the distributed version, and Vectra imposes no technical restriction preventing users from replacing the external core binary.
- **Naming Notice**: Vectra is an independent project and is not affiliated with or endorsed by MetaCubeX. In accordance with upstream downstream naming guidelines, Vectra's brand, repository (`vectra-proxy`), and product identifiers do not contain the upstream core's name.

---

## 2. Optional Windows TUN Driver Library

### Wintun (WireGuard LLC)
- **Role**: Official signed Windows Layer-3 TUN driver library (`wintun.dll`), used solely through its public C API by the external proxy core when TUN mode is enabled (planned integration in Phase 4).
- **License**: WireGuard Prebuilt Binary Distribution License
- **Upstream Website**: https://www.wintun.net/
- **Distribution Notice**: Only unmodified official signed binaries from WireGuard LLC will be distributed, accompanied by the original Wintun copyright and license notice (`licenses/WINTUN-LICENSE.txt`).

---

## 3. Core Frameworks & Libraries (MIT / Apache-2.0 / ISC / Public Domain)

A complete automated license inventory for all Rust crates and npm/pnpm packages will be maintained and verified prior to every release (see `docs/DEPENDENCIES_AND_LICENSES.md`):

- **Tauri 2** & official Tauri plugins — MIT / Apache-2.0
- **Vue 3**, **Vue Router**, **Pinia**, **Vite**, **Tailwind CSS** — MIT
- **Lucide Icons** (`lucide-vue-next`) — ISC
- **SQLite** (via `rusqlite` bundled) — Public Domain / MIT
- **Tokio**, **Reqwest**, **Serde**, **windows-sys**, **Tracing** — MIT / Apache-2.0
