# byva-compute-agent

Jembatan komunikasi dan komputasi antar agent (**Agent 1** dan **Agent 2**) yang berjalan di cloud, terhubung ke **MCP Byva-Brain** yang sama (`https://byva-brain.vercel.app/mcp`).

Ditulis penuh dalam **Rust** (edition 2024, runtime async Tokio) sehingga ringan, cepat, dan cocok dijalankan sebagai service `systemd` di server cloud.

## Yang sudah teruji

- Koneksi langsung ke MCP Byva-Brain production (`byva-brain` v2.0.0, protokol MCP `2026-07-28`) menggunakan SDK resmi Rust `rmcp` dengan transport **Streamable HTTP** + autentikasi **Bearer token**.
- Pengiriman dan penerimaan pesan dua arah antar agent melalui catatan (notes) di Byva-Brain.
- Delegasi tugas, eksekusi tugas bawaan (`echo`, `ping`, `sum`), dan pelaporan status (`assigned → in_progress → completed/failed`).
- Memori bersama antar agent (key-value berbasis catatan `Memori/<kunci>`).
- Retry dengan exponential backoff dan pemulihan sesi otomatis saat koneksi terputus.
- 40 test (`cargo test`): unit + integrasi terhadap mock MCP server.

## Mulai cepat

```bash
git clone https://github.com/val-alpha/byva-compute-agent.git
cd byva-compute-agent
cargo build --release
cp .env.example .env       # isi BYVA_MCP_URL, BYVA_TOKEN, AGENT_ID
./target/release/byva-compute-agent --help
./target/release/byva-compute-agent check
```

Baca [PANDUAN_CEPAT.md](PANDUAN_CEPAT.md) untuk langkah lengkap dan [ARSITEKTUR.md](ARSITEKTUR.md) untuk penjelasan desain.

## Perintah utama

| Perintah | Fungsi |
|---|---|
| `check` | Periksa koneksi ke MCP Byva-Brain |
| `send --to agent-2 --message "..."` | Kirim pesan ke agent lain |
| `receive` | Baca dan proses kotak masuk satu kali |
| `serve` | Daemon: polling kotak masuk + endpoint kesehatan `/health` |
| `task assign/list/status/update` | Delegasi dan pelaporan tugas |
| `memory set/get/list/delete` | Memori bersama antar agent |

## Konfigurasi

Semua konfigurasi dibaca dari variabel lingkungan atau file `.env` (tidak ada credential di source code):

| Variabel | Wajib | Default | Keterangan |
|---|---|---|---|
| `BYVA_MCP_URL` | ya | — | Endpoint MCP, contoh `https://byva-brain.vercel.app/mcp` |
| `BYVA_TOKEN` | ya | — | Bearer token Byva-Brain (fail-closed di server) |
| `AGENT_ID` | ya | — | Identitas agent ini, contoh `agent-1` |
| `PEER_AGENT_ID` | tidak | pasangan otomatis | Agent lawan (default `agent-2`/`agent-1`) |
| `REQUEST_TIMEOUT_SECS` | tidak | `30` | Timeout satu panggilan HTTP |
| `POLL_INTERVAL_SECS` | tidak | `10` | Interval polling mode `serve` |
| `MAX_RETRIES` | tidak | `5` | Percobaan ulang maksimal |
| `RETRY_BASE_DELAY_MS` | tidak | `500` | Delay awal backoff |
| `RETRY_MAX_DELAY_MS` | tidak | `30000` | Delay backoff maksimal |
| `HEALTH_BIND_ADDR` | tidak | `127.0.0.1:8080` | Alamat endpoint `/health` (mode `serve`) |
| `RUST_LOG` | tidak | `info` | Level log terstruktur |

## Deployment

Sediakan `cargo` (Rust stable) di server, build, lalu pasang unit systemd dari [deploy/](deploy/):

```bash
cargo build --release
sudo cp target/release/byva-compute-agent /usr/local/bin/
sudo cp deploy/byva-compute-agent.service /etc/systemd/system/
sudo cp deploy/env.example /etc/byva/byva.env   # isi token di sini
sudo systemctl enable --now byva-compute-agent
```

Panduan lengkap ada di [dokumentasi/INSTALASI.md](dokumentasi/INSTALASI.md).

## Dokumentasi

- [PANDUAN_CEPAT.md](PANDUAN_CEPAT.md) — mulai dalam 5 menit
- [ARSITEKTUR.md](ARSITEKTUR.md) — desain, protokol pesan, dan konvensi tag
- [agents/agent1/PANDUAN.md](agents/agent1/PANDUAN.md) — panduan khusus Agent 1
- [agents/agent2/PANDUAN.md](agents/agent2/PANDUAN.md) — panduan khusus Agent 2
- [dokumentasi/](dokumentasi/) — instalasi, pengaturan Byva-Brain, pemecahan masalah, keamanan
- [contoh/](contoh/) — contoh pemakaian perintah
