# Pengaturan Byva-Brain

byva-compute-agent adalah **klien** MCP; servernya adalah Byva-Brain yang sudah berjalan di production. Bagian ini menjelaskan apa yang perlu dipastikan di sisi Byva-Brain, dan bagaimana agent ini disesuaikan dengannya.

## Fakta Byva-Brain (hasil pemeriksaan langsung)

| Aspek | Nilai |
|---|---|
| Endpoint MCP | `<URL deployment>/mcp` (contoh: `https://byva-brain.vercel.app/mcp`) |
| Transport | **Streamable HTTP** (JSON-RPC 2.0 over HTTP POST; respons streaming SSE; sesi via header `Mcp-Session-Id`) |
| Autentikasi | Header `Authorization: Bearer <BYVA_TOKEN>`, fail-closed di `/mcp` dan `/api/*` |
| Endpoint publik | `GET /api/health` (tanpa token, hanya status konfigurasi) |
| Protokol MCP | Server merespons versi `2026-07-28` (negosiasi otomatis oleh SDK) |
| Implementasi | Express + Node di Vercel, database Postgres (Neon) |
| Versi terverifikasi | `byva-brain` v2.0.0 |

Cek cepat dari mana saja:

```bash
curl -s https://byva-brain.vercel.app/api/health
# {"ok":true,"database":true,"auth":true}
```

## Tool yang tersedia di Byva-Brain

byva-compute-agent menggunakan 8 tool berikut:

| Tool | Kegunaan dalam agent |
|---|---|
| `write_note` | Mengirim pesan, membuat/memperbarui catatan tugas dan memori |
| `read_note` | Membaca isi pesan/tugas/memori |
| `list_notes` | Kotak masuk (filter tag `to-<agent>`) dan daftar tugas/memori |
| `append_note` | Menambahkan catatan ke catatan yang sudah ada |
| `delete_note` | Menghapus pesan yang sudah diproses |
| `search_notes` | Pencarian teks penuh di brain |
| `list_tags` | Rekap jumlah catatan per tag |
| `get_backlinks` | Menelusuri tautan balik antar catatan |

## Konfigurasi di sisi agent

Hanya dua variabel yang menyentuh Byva-Brain:

```env
BYVA_MCP_URL=https://byva-brain.vercel.app/mcp
BYVA_TOKEN=<token>
```

- `BYVA_MCP_URL` harus menunjuk langsung ke path `/mcp`.
- `BYVA_TOKEN` adalah token yang sama untuk kedua agent — keduanya bagian dari satu "otak" bersama; pembeda identitas agent adalah `AGENT_ID`.

## Cara mendapatkan token

Token dikelola oleh pemilik deployment Byva-Brain (aturan di Vercel: environment variable `BYVA_TOKEN`, sensitif). Minta token kepada pemiliknya; **jangan** pernah menaruh token di source code, catatan brain, atau dokumentasi.

Bila token bocor, rotasi di Vercel (`BYVA_TOKEN`) lalu perbarui `/etc/byva/byva.env` di kedua server.

## Uji koneksi sebelum dipakai agent

```bash
byva-compute-agent check
```

Contoh output sukses:

```
Koneksi ke MCP Byva-Brain: OK
  server   : byva-brain v2.0.0
  protokol : 2026-07-28
  tool     : search_notes, read_note, write_note, append_note, list_notes, get_backlinks, list_tags, delete_note
```

## Catatan kompatibilitas

- SDK Rust yang dipakai adalah [`rmcp`](https://crates.io/crates/rmcp) (SDK MCP resmi bahasa Rust) dengan fitur `client` dan `transport-streamable-http-client-reqwest`, sehingga sesi, negosiasi versi protokol, dan pemulihan sesi kedaluwarsa mengikuti spesifikasi MCP resmi.
- Jika Byva-Brain berpindah transport (misalnya kembali ke legacy SSE atau stdio), hanya `src/client.rs` yang perlu diubah; lapisan pesan/tugas/memori tidak terpengaruh.
