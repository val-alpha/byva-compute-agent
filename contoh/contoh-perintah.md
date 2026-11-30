# Contoh Pemakaian Perintah

Asumsi konfigurasi sudah tersedia (`.env` atau variabel lingkungan).

## Koneksi

```bash
# periksa koneksi dan daftar tool Byva-Brain
byva-compute-agent check
```

## Pesan antar agent

```bash
# Agent 1 mengirim pesan ke Agent 2
AGENT_ID=agent-1 byva-compute-agent send --to agent-2 --message "siapkan laporan harian"

# Agent 2 membaca dan memproses kotak masuk (pesan dicetak lalu dihapus)
AGENT_ID=agent-2 byva-compute-agent receive

# isi pesan panjang lewat stdin
echo "laporan panjang banyak baris" | AGENT_ID=agent-1 byva-compute-agent send --to agent-2 --stdin
```

## Tugas

```bash
# delegasi tugas ping (cek kehadiran Agent 2)
AGENT_ID=agent-1 byva-compute-agent task assign --to agent-2 --title "cek kehadiran" --kind ping

# delegasi tugas sum
AGENT_ID=agent-1 byva-compute-agent task assign --to agent-2 --title "jumlahkan" --kind sum --a 19 --b 23

# delegasi tugas echo
AGENT_ID=agent-1 byva-compute-agent task assign --to agent-2 --title "tes echo" --kind echo --text "sinyal hidup"

# Agent 2 memproses semua tugas assigned-nya
AGENT_ID=agent-2 byva-compute-agent receive

# laporan
byva-compute-agent task list
byva-compute-agent task list --to agent-2 --status completed
byva-compute-agent task status --id 11111111-2222-3333-4444-555555555555
```

## Memori bersama

```bash
AGENT_ID=agent-1 byva-compute-agent memory set --key status-node-1 --value "online"
AGENT_ID=agent-2 byva-compute-agent memory get --key status-node-1
byva-compute-agent memory list
byva-compute-agent memory delete --key status-node-1
```

## Daemon

```bash
# mode foreground dengan log debug
RUST_LOG=debug AGENT_ID=agent-1 byva-compute-agent serve

# sebagai service systemd (otomatis saat boot, restart bila gagal)
sudo systemctl enable --now byva-compute-agent
journalctl -u byva-compute-agent -f
curl -s http://127.0.0.1:8080/health
```

## Training byva-v1: fanout shard (Fase 1–4)

```bash
# di node pelaksana (agent-2): aktifkan runner training dulu di .env
#   TRAIN_RUNNER_CMD=/opt/byva/train-worker --shard {shard_id} --total {shards_total} --data={dataset} --out={output} --cores={cores} {args}
#   MAX_JOBS=1
# lalu jalankan daemon agar node terdaftar + heartbeat:
AGENT_ID=agent-2 byva-compute-agent serve

# dari pengirim (agent-1): lihat node yang hidup
AGENT_ID=agent-1 byva-compute-agent nodes

# bagi pekerjaan training menjadi 4 shard ke node hidup beban terendah
AGENT_ID=agent-1 byva-compute-agent task fanout \
  --shards 4 \
  --dataset data/byva-v1-2026.jsonl \
  --cores 2 \
  --output-prefix hasil/byva-v1 \
  --arg --epochs=3
# catat group yang dicetak, lalu pantau:
AGENT_ID=agent-1 byva-compute-agent task list --group <group-id>

# setelah semua shard selesai, tulis laporan markdown ke Byva-Brain
AGENT_ID=agent-1 byva-compute-agent task aggregate --group <group-id>
```

Panduan lengkap training: [dokumentasi/TRAINING_BYVA_V1.md](../dokumentasi/TRAINING_BYVA_V1.md).
