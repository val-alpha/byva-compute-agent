# Panduan Agent 2 (penerima / pelaksana)

Instruksi sederhana untuk memasang Agent 2 di cloud server kedua.

## Langkah 1 — Clone repository

```bash
git clone https://github.com/val-alpha/byva-compute-agent.git
cd byva-compute-agent
```

## Langkah 2 — Install Rust jika belum tersedia

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
rustc --version   # minimal 1.90 (edition 2024)
```

## Langkah 3 — Build

```bash
cargo build --release
```

## Langkah 4 — Baca panduan Byva-Brain

- [../dokumentasi/PENGATURAN_BYVA_BRAIN.md](../dokumentasi/PENGATURAN_BYVA_BRAIN.md)
- [../ARSITEKTUR.md](../ARSITEKTUR.md) (opsional, untuk memahami konvensi catatan)

## Langkah 5 — Konfigurasi identitas agent-2

```bash
sudo mkdir -p /etc/byva
sudo cp deploy/env.example /etc/byva/byva.env
```

Isi `/etc/byva/byva.env`:

```env
BYVA_MCP_URL=https://byva-brain.vercel.app/mcp
BYVA_TOKEN=<token yang sama dengan Agent 1>
AGENT_ID=agent-2
```

## Langkah 6 — Pemeriksaan koneksi

```bash
./target/release/byva-compute-agent check
```

## Langkah 7 — Kirim pesan percobaan ke Agent 1

```bash
AGENT_ID=agent-2 ./target/release/byva-compute-agent send \
  --to agent-1 --message "halo dari agent-2, koneksi berjalan"
```

Di server Agent 1, pesan akan muncul lewat `receive` atau daemon `serve`.

## Langkah 8 — Jalankan daemon (opsional tapi disarankan)

```bash
sudo cp deploy/byva-compute-agent.service /etc/systemd/system/
sudo systemctl enable --now byva-compute-agent
```

Agent 2 akan otomatis memproses tugas yang didelegasikan Agent 1 (`ping`, `echo`, `sum`) dan melaporkan statusnya kembali ke catatan tugas di Byva-Brain.

## Verifikasi akhir

```bash
./target/release/byva-compute-agent task list --to agent-2
curl -s http://127.0.0.1:8080/health
```
