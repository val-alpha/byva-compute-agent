# Pengaturan Agent 1 (cloud server pertama)

## Ringkasan

| Item | Nilai |
|---|---|
| `AGENT_ID` | `agent-1` |
| Peran | Pengirim perintah, pendelegasi tugas |
| Endpoint kesehatan | `http://127.0.0.1:8080/health` (default) |

## Langkah

1. Ikuti [INSTALASI.md](INSTALASI.md) sampai binary terpasang di `/usr/local/bin/`.
2. Isi `/etc/byva/byva.env`:

   ```env
   BYVA_MCP_URL=https://byva-brain.vercel.app/mcp
   BYVA_TOKEN=<token-byva-brain>
   AGENT_ID=agent-1
   PEER_AGENT_ID=agent-2
   HEALTH_BIND_ADDR=127.0.0.1:8080
   ```

3. Aktifkan service:

   ```bash
   sudo systemctl enable --now byva-compute-agent
   ```

4. Verifikasi:

   ```bash
   set -a; source /etc/byva/byva.env; set +a
   byva-compute-agent check
   curl -s http://127.0.0.1:8080/health
   ```

## Uji pertama ke Agent 2

```bash
byva-compute-agent send --to agent-2 --message "pesan percobaan dari agent-1"
```

Pastikan Agent 2 sudah terpasang dan daemonnya berjalan, lalu cek laporan tugas:

```bash
byva-compute-agent task assign --to agent-2 --title "cek kehadiran" --kind ping
byva-compute-agent task list --to agent-2
```

## Port yang perlu dibuka

Tidak ada — agent hanya **menghubungi keluar** ke Byva-Brain (HTTPS 443). Endpoint `/health` default hanya mendengarkan di `127.0.0.1`, tidak terekspos ke publik.
