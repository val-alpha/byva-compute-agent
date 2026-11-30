# Training byva-v1 dengan pembagian tugas CPU (Fase 1–4)

Dokumen ini menjelaskan cara memakai `byva-compute-agent` sebagai datacenter kecil untuk membagi pekerjaan training byva-v1 ke beberapa cloud server (Agent 1, Agent 2, dan seterusnya).

## Prinsip

- **Byva-Brain adalah papan koordinasi**: tugas `train-shard` dikirim sebagai catatan `Tugas/<uuid>` dengan payload parameter.
- **Setiap node menentukan sendiri caranya mengeksekusi** lewat `TRAIN_RUNNER_CMD` — brain tidak bisa menyuruh node menjalankan perintah arbitrer.
- **Node tidak aktif tidak menggantungkan kerja**: tugas yang macet direset otomatis dan bisa diambil node lain.

## Peran dua sisi

| Sisi | Peran | Konfigurasi kunci |
|---|---|---|
| Pengirim (mis. agent-1) | memecah training menjadi shard (`task fanout`), memantau, mengagregasi | tanpa `TRAIN_RUNNER_CMD` juga boleh |
| Pelaksana (mis. agent-2) | menjalankan daemon `serve`, mengeksekusi shard, melaporkan hasil | wajib `TRAIN_RUNNER_CMD` + `MAX_JOBS` |

## Langkah di node pelaksana (agent-2)

1. Isi `.env` atau `/etc/byva/byva.env`:

   ```
   BYVA_MCP_URL=https://byva-brain.vercel.app/mcp
   BYVA_TOKEN=<token dari deployment Anda>
   AGENT_ID=agent-2
   TRAIN_RUNNER_CMD=/opt/byva/train-worker --shard {shard_id} --total {shards_total} --data={dataset} --out={output} --cores={cores} {args}
   TRAIN_WORKDIR=/var/lib/byva/jobs
   MAX_JOBS=1
   ```

2. Jalankan daemon:

   ```bash
   sudo systemctl enable --now byva-compute-agent
   ```

   Sejak siklus pertama, node mendaftarkan kapasitas (`node.agent-2.cores`, `.mem_mb`, `.jobs`) dan mengirim heartbeat tiap siklus. Daemon juga mengeksekusi tugas `train-shard` yang masuk dan menulis progres berkala ke catatan `Log/<task-id>`.

## Langkah di pengirim (agent-1)

1. Pastikan ada node hidup:

   ```bash
   byva-compute-agent nodes
   ```

2. Bagi pekerjaan:

   ```bash
   byva-compute-agent task fanout \
     --shards 4 \
     --dataset data/byva-v1-2026.jsonl \
     --cores 2 \
     --output-prefix hasil/byva-v1 \
     --arg --epochs=3
   ```

   Hasilnya satu `group_id` dan 4 tugas `train-shard` yang dibagikan round-robin ke node hidup dengan beban terendah. Target eksplisit: `--to agent-2`.

3. Pantau:

   ```bash
   byva-compute-agent task list --group <group-id>
   byva-compute-agent task status --id <task-id>
   ```

4. Setelah semua shard `completed`/`failed`, tulis laporan:

   ```bash
   byva-compute-agent task aggregate --group <group-id>
   ```

   Laporan markdown tersimpan sebagai catatan `Laporan/<group-id>` di Byva-Brain (tabel shard → status → hasil, termasuk exit code, durasi, log tail, dan jalur output per shard).

## Pemulihan otomatis

- Node pelaksana mati → heartbeat-nya kedaluwarsa (> `HEARTBEAT_TIMEOUT_SECS`) → node mana pun yang menjalankan `serve` mereset tugas `in_progress` milik node itu menjadi `assigned` lagi, sehingga shard bisa dieksekusi ulang.
- Node pelaksana hidup lagi → saat startup ia mereset tugas `in_progress` miliknya sendiri yang tidak lagi berjalan di runner-nya.
- Node yang sedang menjalankan job tidak pernah di-reclaim karena jobnya terdaftar di registry runner.

## Batas dan catatan

- Dataset dan output harus jalur **relatif** di node pelaksana; runner sendiri yang mengunduh/membaca dataset lokal.
- `MAX_JOBS` adalah satu-satunya kendali konkurensi antar job; alokasi CPU per job diserahkan ke runner (`--cores={cores}` diteruskan ke runner Anda).
- Progres ke Byva-Brain ditulis tiap `PROGRESS_INTERVAL_SECS` (default 30 s); jangan terlalu kecil agar tidak membebani kuota Vercel.
- Uji integrasi di `cargo test` memakai mock MCP server; skenario produksi pertama sebaiknya diuji dengan shard kecil (`--shards 1`) sebelum skala penuh.
