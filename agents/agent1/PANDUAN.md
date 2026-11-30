# Panduan Agent 1 (pengirim / pendelegasi)

Agent 1 berjalan di cloud server pertama dan biasanya berperan sebagai pengirim perintah serta pendelegasi tugas.

## Checklist persiapan

1. Clone repository:

   ```bash
   git clone https://github.com/val-alpha/byva-compute-agent.git
   cd byva-compute-agent
   ```

2. Install Rust jika belum tersedia (lihat [../dokumentasi/INSTALASI.md](../dokumentasi/INSTALASI.md)).

3. Build:

   ```bash
   cargo build --release
   ```

4. Baca panduan Byva-Brain: [../dokumentasi/PENGATURAN_BYVA_BRAIN.md](../dokumentasi/PENGATURAN_BYVA_BRAIN.md).

5. Siapkan konfigurasi server (tanpa token di source code):

   ```bash
   sudo mkdir -p /etc/byva
   sudo cp deploy/env.example /etc/byva/byva.env
   # isi BYVA_MCP_URL, BYVA_TOKEN, dan AGENT_ID=agent-1 di /etc/byva/byva.env
   sudo cp deploy/byva-compute-agent.service /etc/systemd/system/
   sudo systemctl enable --now byva-compute-agent
   ```

## Pemeriksaan koneksi

```bash
./target/release/byva-compute-agent check
```

Harus menampilkan `Koneksi ke MCP Byva-Brain: OK` dan 8 tool Byva-Brain.

## Uji pertama: kirim pesan ke Agent 2

```bash
AGENT_ID=agent-1 ./target/release/byva-compute-agent send \
  --to agent-2 --message "pesan percobaan dari agent-1"
```

Minta operator Agent 2 menjalankan `receive`, atau pastikan daemon `serve` Agent 2 aktif. Cek juga laporan status service:

```bash
systemctl status byva-compute-agent
curl -s http://127.0.0.1:8080/health
```

## Delegasi tugas

```bash
AGENT_ID=agent-1 ./target/release/byva-compute-agent task assign \
  --to agent-2 --title "cek kehadiran" --kind ping
AGENT_ID=agent-1 ./target/release/byva-compute-agent task list --to agent-2
```

## Membaca balasan

Balasan dari Agent 2 masuk ke kotak masuk Agent 1:

```bash
AGENT_ID=agent-1 ./target/release/byva-compute-agent receive
```

Jika daemon `serve` aktif, balasan otomatis dicetak di log (`journalctl -u byva-compute-agent -f`).
