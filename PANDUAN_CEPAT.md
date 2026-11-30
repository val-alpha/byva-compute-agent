# Panduan Cepat byva-compute-agent

Panduan ini membuat dua agent (Agent 1 dan Agent 2) saling berkomunikasi melalui MCP Byva-Brain yang sama.

## 1. Prasyarat

- Rust stable (>= 1.90, edition 2024). Cek: `rustc --version`. Belum ada? Ikuti [dokumentasi/INSTALASI.md](dokumentasi/INSTALASI.md).
- URL endpoint MCP Byva-Brain dan Bearer token-nya. Baca [dokumentasi/PENGATURAN_BYVA_BRAIN.md](dokumentasi/PENGATURAN_BYVA_BRAIN.md).

## 2. Build

```bash
cargo build --release
```

Hasilnya binary: `./target/release/byva-compute-agent`.

## 3. Konfigurasi

Salin contoh konfigurasi lalu isi:

```bash
cp .env.example .env
```

```env
BYVA_MCP_URL=https://byva-brain.vercel.app/mcp
BYVA_TOKEN=<token-byva-brain>
AGENT_ID=agent-1
```

> Jangan pernah menyimpan token di source code atau meng-commit file `.env`.
> Di server cloud gunakan `EnvironmentFile` systemd, lihat [deploy/](deploy/).

## 4. Pemeriksaan koneksi

```bash
./target/release/byva-compute-agent check
```

Output yang benar menampilkan `Koneksi ke MCP Byva-Brain: OK` beserta 8 tool (`write_note`, `read_note`, `list_notes`, `append_note`, `delete_note`, `search_notes`, `list_tags`, `get_backlinks`).

## 5. Uji kirim-terima dua agent

Di server Agent 1:

```bash
AGENT_ID=agent-1 ./target/release/byva-compute-agent send --to agent-2 --message "halo dari agent 1"
```

Di server Agent 2:

```bash
AGENT_ID=agent-2 ./target/release/byva-compute-agent receive
```

Agent 2 akan mencetak pesan tersebut dan menghapusnya dari kotak masuk (pesannya sudah diproses).

## 6. Uji delegasi tugas

Agent 1 mendelegasikan tugas:

```bash
AGENT_ID=agent-1 ./target/release/byva-compute-agent task assign \
  --to agent-2 --title "uji ping" --kind ping
```

Agent 2 memprosesnya (mode `receive` sekali atau daemon `serve`):

```bash
AGENT_ID=agent-2 ./target/release/byva-compute-agent receive
```

Laporan status tugas dapat dilihat siapa pun:

```bash
./target/release/byva-compute-agent task list
./target/release/byva-compute-agent task status --id <uuid-tugas>
```

Jenis tugas bawaan: `echo` (kembalikan teks), `ping` (cek kehadiran agent), `sum` (penjumlahan dua angka), dan `train-shard` (job training nyata, Fase 1–4).

Untuk pembagian kerja training byva-v1 (fanout shard, node, laporan grup), lihat [dokumentasi/TRAINING_BYVA_V1.md](dokumentasi/TRAINING_BYVA_V1.md).

## 7. Uji memori bersama

```bash
AGENT_ID=agent-1 ./target/release/byva-compute-agent memory set --key status-node-1 --value "online"
AGENT_ID=agent-2 ./target/release/byva-compute-agent memory get --key status-node-1
```

## 8. Jalankan sebagai service (daemon)

```bash
AGENT_ID=agent-1 ./target/release/byva-compute-agent serve
```

Mode `serve` melakukan polling kotak masuk, memproses tugas, menjaga koneksi tetap hidup dengan retry + reconnect, dan membuka endpoint kesehatan di `/health`. Untuk berjalan otomatis saat boot, pasang unit systemd: [dokumentasi/INSTALASI.md](dokumentasi/INSTALASI.md).

## Langkah lebih lanjut

- [agents/agent1/PANDUAN.md](agents/agent1/PANDUAN.md) — checklist khusus Agent 1
- [agents/agent2/PANDUAN.md](agents/agent2/PANDUAN.md) — checklist khusus Agent 2
- [dokumentasi/PEMECAHAN_MASALAH.md](dokumentasi/PEMECAHAN_MASALAH.md) — bila koneksi gagal
