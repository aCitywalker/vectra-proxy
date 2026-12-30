# Third-Party Notices & Open-Source Attribution

Vectra's own source code in this repository is licensed under the **MIT License** (see [LICENSE](LICENSE)).

Vectra integrates or references independent third-party components under their own respective licenses. None of the GPL-licensed source code below is copied into, merged with, or statically/dynamically linked into Vectra's MIT-licensed modules.

---

## 1. Automated Dependency Audit Summary (v0.1.0)

- **Rust Backend (`src-tauri`, Windows `x86_64-pc-windows-msvc` target)**: Audited via `cargo metadata --filter-platform x86_64-pc-windows-msvc --offline` across all **340** resolved crates — **0 GPL / LGPL / AGPL crates** found. All crates use MIT, Apache-2.0, BSD, ISC, Zlib, or compatible permissive licenses.
- **Frontend (`package.json`)**: All direct runtime dependencies (`vue`, `vue-router`, `pinia`, `lucide-vue-next`, `@tauri-apps/api`, `@tauri-apps/plugin-dialog`, `@tauri-apps/plugin-opener`) use MIT, Apache-2.0, or ISC licenses.

---

## 2. Independent External Proxy Core

### Mihomo (MetaCubeX)
- **Role**: Independent external proxy engine process communicating with Vectra exclusively over local loopback (`127.0.0.1`) HTTP/WebSocket APIs.
- **License**: GNU General Public License v3.0 (GPL-3.0) — full license text bundled at [licenses/GPL-3.0.txt](licenses/GPL-3.0.txt) (and copied to `<INSTALL_DIR>\licenses\MIHOMO-GPL-3.0.txt` by the Windows installer).
- **Pinned Official Release**: `v1.19.36` (`mihomo-windows-amd64-compatible-v1.19.36.zip`)
- **Official Zip SHA-256**: `db4f54de11ebc2e8dcfeb1fe5bee722a4cdcafe66c5f79fc652a55ad98911609`
- **Extracted Binary SHA-256**: `b52a72e207ada0074425e75e7bdf8c0cfdf30d5db507a6d9bc52acd7efa1a74b`
- **Upstream Repository & Corresponding Source Code**: https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.36
- **Distribution Notice**:
  - Vectra's Windows installer (`Vectra-0.1.0-x64-setup.exe`) bundles the unmodified official upstream `Mihomo v1.19.36` Windows `amd64` executable as a strictly separate, independent external binary deployed to `<INSTALL_DIR>\core\mihomo.exe` (aggregate distribution under GPL-3.0 Section 5; zero GPL source code is copied into or linked with Vectra's MIT-licensed modules).
  - Full GPL-3.0 license text is included both in this repository (`licenses/GPL-3.0.txt`) and in every installed copy (`<INSTALL_DIR>\licenses\MIHOMO-GPL-3.0.txt`).
  - Users can obtain the exact corresponding source code from the upstream release tag (`https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.36`), and Vectra imposes no technical restriction preventing users from replacing the external core binary via Settings → Core Maintenance.
- **Naming Notice**: Vectra is an independent project and is not affiliated with or endorsed by MetaCubeX. In accordance with upstream downstream naming guidelines, Vectra's brand, repository (`vectra-proxy`), installer (`Vectra-0.1.0-x64-setup.exe`), and virtual adapter (`Vectra`) do not contain the upstream core's name.

---

## 3. Optional Windows TUN Driver Library & Bundled GeoIP Database

### Wintun (WireGuard LLC)
- **Role**: Official signed Windows Layer-3 TUN driver library (`wintun.dll`), invoked solely via its public C API by the external proxy core when TUN mode is enabled.
- **Pinned Official Release**: `0.14.1` (`wintun-0.14.1.zip`, `bin/amd64/wintun.dll`)
- **Official Zip SHA-256**: `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`
- **License**: WireGuard Prebuilt Binary Distribution License ([licenses/WINTUN-LICENSE.txt](licenses/WINTUN-LICENSE.txt), bundled in installer as `licenses\WINTUN-LICENSE.txt`).
- **Upstream Website**: https://www.wintun.net/

### MetaCubeX GeoIP Database (`geoip.metadb`)
- **Role**: Offline GeoIP database bundled into `<INSTALL_DIR>\core\geoip.metadb` so `GEOIP,CN` rules evaluate cleanly on first launch without requiring direct GitHub access.
- **SHA-256**: `a36c3a86af84f2d10c76dd05c96b77fb71b30ea7aa67ea906bbc699caf65b414`
- **Upstream Repository**: https://github.com/MetaCubeX/meta-rules-dat (derived from MaxMind GeoLite2 / CC-BY-SA-4.0 / upstream data notices).

---

## 4. Direct Rust & Frontend Frameworks / Libraries

| Component | Version (v0.1.0) | License |
|---|---|---|
| `tauri` & official plugins (`autostart`, `dialog`, `opener`, `single-instance`) | `2.13.1` / `2.x` | Apache-2.0 OR MIT |
| `rusqlite` (bundled SQLite) | `0.32.1` | MIT (SQLite: Public Domain) |
| `tokio` / `tokio-tungstenite` / `futures-util` | `1.55.1` / `0.26.2` / `0.3.34` | MIT / Apache-2.0 |
| `reqwest` (`rustls-tls-native-roots`) | `0.12.28` | MIT OR Apache-2.0 |
| `serde` / `serde_json` / `serde_yaml_ng` | `1.0.230` / `1.0.157` / `0.10.0` | MIT OR Apache-2.0 |
| `windows-sys` / `winreg` | `0.61.2` / `0.56.0` | MIT OR Apache-2.0 |
| `sha2` / `uuid` / `chrono` / `url` / `urlencoding` / `zip` | `0.11` / `1.x` / `0.4` / `2.x` | MIT / Apache-2.0 |
| `vue` / `vue-router` / `pinia` / `tailwindcss` / `vite` | `3.5.48` / `4.6.5` / `3.0.4` / `4.x` / `6.x` | MIT |
| `lucide-vue-next` | `0.511.0` | ISC |
