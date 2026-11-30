# byva-compute-agent

Jembatan komunikasi dan komputasi antar agent (**Agent 1** dan **Agent 2**) yang berjalan di cloud, terhubung ke **MCP Byva-Brain** yang sama (`https://byva-brain.vercel.app/mcp`).

Ditulis penuh dalam **Rust** (edition 2024, runtime async Tokio) sehingga ringan, cepat, dan cocok dijalankan sebagai service `systemd` di server cloud.

## Yang sudah teruji

- Koneksi langsung ke MCP Byva-Brain production (`byva-brain` v2.0.0, protokol MCP `2026-07-28`) menggunakan SDK resmi Rust `rmcp` dengan transport **Streamable HTTP** + autentikasi **Bearer token**.
- Pengiriman dan penerimaan pesan dua arah antar agent melalui catatan (notes) di Byva-Brain.
- Delegasi tugas, eksekusi tugas bawaan (`echo`, `ping`, `sum`), dan pelaporan status (`assigned → in_progress → completed/failed`).
- Memori bersama antar agent (key-value berbasis catatan `Memori/<kunci>`).
- Retry dengan exponential backoff dan pemulihan sesi otomatis saat koneksi terputus.
- 61 test (`cargo test`): unit + integrasi terhadap mock MCP server.

## Fase 1–4: fondasi datacenter training byva-v1

- **Fase 1 — eksekusi nyata**: tipe tugas `train-shard` menjalankan job proses asinkron (Tokio) di node pelaksana. Perintah runner dikonfigurasi **lokal** di node (`TRAIN_RUNNER_CMD`), brain hanya mengirim parameter shard — tidak ada shell, tidak ada command arbitrer. Output job (exit code, durasi, log tail) dilaporkan kembali ke tugas.
- **Fase 2 — kapasitas & antrian**: setiap node mendeteksi core/memori, mendaftar ke memori bersama (`node.<agent>.*`), dan mengirim heartbeat tiap siklus `serve`. `task fanout` membagi pekerjaan menjadi N shard dan membagikannya ke node hidup dengan beban terendah.
- **Fase 3 — artefak & laporan**: jalur hasil per shard dilaporkan di data tugas; `task aggregate --group <id>` menulis laporan markdown `Laporan/<grup>` setelah semua shard selesai.
- **Fase 4 — pemulihan job**: tugas `in_progress` milik node yang heartbeat-nya kedaluwarsa (atau milik sendiri tapi pekerjaannya hilang) direset otomatis ke `assigned` sehingga shard tidak menggantung selamanya.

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
| `task fanout --shards N ...` | Bagi pekerjaan training menjadi N shard ke node hidup |
| `task aggregate --group <id>` | Agregasi hasil shard + tulis laporan grup |
| `memory set/get/list/delete` | Memori bersama antar agent |
| `nodes` | Daftar node komputasi hidup (cores/mem/jobs/heartbeat) |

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
| `TRAIN_RUNNER_CMD` | tidak | — | Template perintah runner training lokal (aktivasi tipe `train-shard`) |
| `TRAIN_WORKDIR` | tidak | `byva-jobs` | Direktori kerja job training |
| `MAX_JOBS` | tidak | `1` | Job training paralel maksimal per node |
| `HEARTBEAT_TIMEOUT_SECS` | tidak | `120` | Umur heartbeat sebelum node dianggap mati |
| `PROGRESS_INTERVAL_SECS` | tidak | `30` | Interval catatan progres job ke Byva-Brain |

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
- [dokumentasi/TRAINING_BYVA_V1.md](dokumentasi/TRAINING_BYVA_V1.md) — pembagian tugas CPU untuk training byva-v1 (Fase 1–4)
- [contoh/](contoh/) — contoh pemakaian perintah
