# Pengaturan Agent 2 (cloud server kedua)

## Ringkasan

| Item | Nilai |
|---|---|
| `AGENT_ID` | `agent-2` |
| Peran | Pelaksana tugas, pelapor status |
| Endpoint kesehatan | `http://127.0.0.1:8080/health` (default) |

## Langkah

1. Ikuti [INSTALASI.md](INSTALASI.md) sampai binary terpasang.
2. Isi `/etc/byva/byva.env`:

   ```env
   BYVA_MCP_URL=https://byva-brain.vercel.app/mcp
   BYVA_TOKEN=<token-byva-brain>
   AGENT_ID=agent-2
   PEER_AGENT_ID=agent-1
   HEALTH_BIND_ADDR=127.0.0.1:8080
   ```

3. Aktifkan service:

   ```bash
   sudo systemctl enable --now byva-compute-agent
   ```

4. Verifikasi koneksi:

   ```bash
   set -a; source /etc/byva/byva.env; set +a
   byva-compute-agent check
   ```

## Uji pertama ke Agent 1

Kirim pesan percobaan ke Agent 1:

```bash
byva-compute-agent send --to agent-1 --message "halo dari agent-2"
```

Di server Agent 1, pesan muncul lewat `receive` atau log `journalctl -u byva-compute-agent -f`.

## Memastikan tugas dikerjakan

Daemon `serve` otomatis memproses tugas dengan status `assigned` yang ditujukan ke `agent-2`:

- status berubah `assigned → in_progress → completed/failed`;
- hasil dieksekusi langsung (jenis bawaan `ping`, `echo`, `sum`);
- laporan tersimpan pada catatan `Tugas/<uuid>` di Byva-Brain.

Pantau:

```bash
byva-compute-agent task list --to agent-2
journalctl -u byva-compute-agent -f
```
