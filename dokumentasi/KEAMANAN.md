# Keamanan

## Prinsip

1. **Tidak ada credential di source code.** `BYVA_TOKEN` hanya ada di variabel lingkungan atau `EnvironmentFile` systemd (`/etc/byva/byva.env`, permission `600`). File `.env` masuk `.gitignore`.
2. **Fail-closed di server.** Byva-Brain menolak semua permintaan `/mcp` tanpa `Authorization: Bearer <token>`. Agent mengirim token pada setiap permintaan (termasuk handshake `initialize`).
3. **Tidak ada eksekusi perintah arbitrer.** Tugas bawaan (`echo`, `ping`, `sum`) aman sepenuhnya. Untuk tipe `train-shard` (Fase 1–4) berlaku model keamanan khusus, lihat bagian di bawah.
4. **Endpoint kesehatan lokal.** `/health` default mendengarkan `127.0.0.1` saja. Bila ingin diakses monitoring, pindahkan ke antarmuka internal dan tetap batasi jaringan.
5. **Input divalidasi.** `AgentId` dan kunci memori dibatasi karakternya sehingga tidak bisa disisipkan sebagai injeksi judul catatan.

## Model keamanan runner training (train-shard)

Tipe tugas `train-shard` mengeksekusi proses nyata, sehingga dirancang dengan batasan berikut:

- **Brain hanya mengirim parameter, bukan perintah.** Payload terbatas pada field tervalidasi: `shard_id`, `shards_total`, `dataset`, `output`, `cores`, `args`, `group_id`.
- **Perintah ditentukan lokal di node** melalui `TRAIN_RUNNER_CMD`. Node tanpa variabel ini menolak tipe `train-shard` (tugas ditandai gagal dengan alasan jelas).
- **Tanpa shell.** Eksekusi memakai `tokio::process::Command` langsung (argv), sehingga tidak ada interpolasi shell, pipe, atau `; rm -rf` yang bisa dieksekusi.
- **Jalur divalidasi.** `dataset` dan `output` wajib relatif: tanpa `/absolut`, tanpa komponen `..`, tidak boleh kosong; job berjalan di `TRAIN_WORKDIR`.
- **`{args}` dibatasi argv.** Argumen tambahan dipisah menjadi argv (dipisah spasi saat fanout mengirimnya), tidak pernah digabung menjadi satu string shell.
- **Kuota sumber daya.** `MAX_JOBS` membatasi jumlah job paralel per node (Semaphore Tokio); job dijalankan sebagai proses biasa di user systemd non-privileged (lihat unit `deploy/byva-compute-agent.service`).
- **Pembatasan lebih lanjut disarankan** di sisi sistem: jalankan runner sebagai user khusus, batasi jaringan keluar job (mis. `systemd-nspawn`/firewall per-user), dan pasang kuota disk untuk `TRAIN_WORKDIR`.

## Rotasi token BYVA

Token dipakai bersama oleh Agent 1, Agent 2, dan klien MCP lain (misalnya klien otomasi pribadi). Bila token pernah terekspos (chat, log, dsb.):

1. Buat token baru di sisi deployment Byva-Brain (environment variable `BYVA_TOKEN` di Vercel) dan redeploy.
2. Perbarui `/etc/byva/byva.env` di kedua server: `sudo nano /etc/byva/byva.env`.
3. `sudo systemctl restart byva-compute-agent` di kedua server.
4. Verifikasi: `byva-compute-agent check`.

Selama rotasi, klien dengan token lama akan menerima error 401/403 tanpa retry — tidak ada upaya berulang yang bisa memicu lockout.

## Perilaku saat kegagalan

| Kejadian | Perilaku agent |
|---|---|
| Koneksi terputus sementara | Retry exponential backoff (default 5x, 500 ms–30 s) |
| Sesi MCP kedaluwarsa (404) | Handshake ulang otomatis, permintaan dicoba ulang sekali |
| Autentikasi ditolak (401/403) | Berhenti, tidak diulang, dilaporkan sebagai error |
| Mode `serve` gagal satu siklus | Log error terstruktur, siklus berikutnya tetap berjalan |
| Proses keluar/crash | systemd `Restart=always` memulai ulang dalam 5 detik |

## Praktik saat berkontribusi

- Jangan pernah menempel token asli pada issue, PR, dokumentasi, atau catatan Byva-Brain.
- Uji dengan mock MCP server (`cargo test`) atau server Byva-Brain milik sendiri, bukan production orang lain.
- `cargo test` tidak membutuhkan kredensial dan tidak menyentuh jaringan publik.
