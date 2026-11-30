# Pemecahan Masalah

## `konfigurasi tidak valid: BYVA_MCP_URL wajib diisi`

- File `.env` tidak ada di direktori kerja, atau variabel lingkungan belum diatur.
- Saat menguji manual dengan env file systemd: `set -a; source /etc/byva/byva.env; set +a`.

## `autentikasi ke Byva-Brain ditolak (401/403)`

- `BYVA_TOKEN` kosong, salah, atau sudah dirotasi di sisi Byva-Brain.
- Error ini **tidak** diulang otomatis oleh agent — perbaiki token lalu jalankan ulang.
- Cek endpoint publik dulu: `curl -s https://byva-brain.vercel.app/api/health`. Bila `auth:false`, token di server Byva-Brain bermasalah (bukan sisi agent).

## `handshake MCP gagal: ... Unexpected content type`

Endpoint `BYVA_MCP_URL` tidak menunjuk ke path `/mcp`. Pastikan nilainya berakhiran `/mcp`.

## `gagal sementara setelah N percobaan`

- Jaringan server ke Byva-Brain terputus cukup lama. Cek konektivitas: `curl -sv https://byva-brain.vercel.app/api/health`.
- Tingkatkan ketahanan lewat `MAX_RETRIES` dan `RETRY_MAX_DELAY_MS`.
- Mode `serve` tidak akan berhenti karena ini; dia mencoba lagi setiap interval polling. Unit systemd juga memulai ulang proses bila benar-benar keluar.

## Pesan tidak sampai ke agent lain

1. Pastikan `AGENT_ID` pengirim dan `--to` tujuan benar (kotak masuk difilter dengan tag `to-<agent>`).
2. Cek isi brain langsung: `byva-compute-agent` tidak punya perintah baca brain mentah — gunakan catatan `Pesan/<uuid>` lewat klien MCP lain, atau jalankan `receive` pada agent tujuan.
3. Ingat: pesan yang sudah dibaca `receive` **dihapus** dari kotak masuk. Menjalankan `receive` dua kali berarti pesan pertama sudah tidak ada.

## Tugas tidak diproses oleh Agent 2

- Status tugas mungkin bukan `assigned`: cek `task status --id <uuid>`.
- Daemon Agent 2 harus berjalan (`systemctl status byva-compute-agent`) atau jalankan `AGENT_ID=agent-2 byva-compute-agent receive` manual.
- Jenis tugas yang tidak dikenal akan dilaporkan `failed` dengan alasan pada catatan tugas.

## Tugas train-shard ditandai gagal: "node ini tidak mengonfigurasi TRAIN_RUNNER_CMD"

- Node pelaksana belum mengatur `TRAIN_RUNNER_CMD` di `.env`/`/etc/byva/byva.env`. Tipe `train-shard` hanya jalan di node yang mengaktifkannya.
- Setelah mengisi variabel, `sudo systemctl restart byva-compute-agent`.
- Gunakan `task fanout --to <agent>` eksplisit agar shard hanya ke node yang punya runner.

## Tidak ada node saat `task fanout --to auto` atau `nodes` kosong

- Belum ada node lain yang menjalankan `serve` (heartbeat tidak ada atau sudah kedaluwarsa > `HEARTBEAT_TIMEOUT_SECS`).
- Pastikan daemon pelaksana hidup: `systemctl status byva-compute-agent`, lalu tunggu satu siklus polling.

## Job training berjalan tapi tugas tidak kunjung selesai

- Hasil job dilaporkan pada siklus `serve` berikutnya; pastikan daemon tetap berjalan.
- Cek progres berkala di catatan `Log/<task-id>` di Byva-Brain.
- Jika proses agent mati saat job berjalan, saat hidup kembali tugas akan direset ke `assigned` (reclaim) dan dieksekusi ulang.

## Endpoint `/health` tidak merespons

- `/health` hanya dibuka pada mode `serve`, bukan oleh perintah `check`/`send`/`receive`.
- Cek `HEALTH_BIND_ADDR`; default `127.0.0.1:8080`. Bila port dipakai proses lain, ubah nilainya.

## Log penuh warna ANSI di journalctl

Set `RUST_LOG=info` di `/etc/byva/byva.env`; bila journal menampilkan kode warna, itu bawaan `tracing_subscriber`. Tambahkan `NO_COLOR=1` pada environment service bila mengganggu.

## Mereset penuh

```bash
sudo systemctl stop byva-compute-agent
# periksa catatan sisa di Byva-Brain (tag: byva-compute-agent, pesan, tugas, memori)
sudo systemctl start byva-compute-agent
```
