# Arsitektur byva-compute-agent

## Ringkasan

`byva-compute-agent` adalah binary Rust tunggal yang dijalankan oleh Agent 1 dan Agent 2 (masing-masing di cloud server sendiri) sebagai **klien MCP** ke **MCP Byva-Brain yang sama**. Seluruh komunikasi antar agent, delegasi tugas, dan memori bersama dialirkan melalui catatan (notes) di Byva-Brain.

```
┌───────────────┐      Streamable HTTP + Bearer      ┌──────────────────┐
│   Agent 1     │◄──────────────────────────────────►│    Byva-Brain    │
│ (cloud, Rust) │        MCP endpoint /mcp           │  (Vercel+Neon)   │
└───────────────┘                                    └────────▲─────────┘
                                                      │        │
┌───────────────┐      Streamable HTTP + Bearer       │        │
│   Agent 2     │◄────────────────────────────────────┘        │
│ (cloud, Rust) │                                              │
└───────────────┘                                              │
                                                     (8 tool notes:
                     write_note, read_note, list_notes, append_note,
                     delete_note, search_notes, list_tags, get_backlinks)
```

## Bukti kompatibilitas Byva-Brain (diverifikasi langsung)

Spesifikasi mengwajibkan penyesuaian terhadap implementasi MCP Byva-Brain yang sebenarnya. Hasil pemeriksaan terhadap server production:

- **Endpoint**: `<URL deployment>/mcp`, didokumentasikan pada catatan "Cara Pakai" di brain itu sendiri.
- **Transport**: **Streamable HTTP** (JSON-RPC 2.0 over HTTP POST, sesi via header `Mcp-Session-Id`, SSE untuk respons streaming) — bukan stdio, bukan legacy SSE.
- **Autentikasi**: header `Authorization: Bearer <BYVA_TOKEN>`; server bersifat fail-closed; `/api/health` publik hanya untuk status konfigurasi.
- **Protokol**: server menjawab dengan protokol MCP versi `2026-07-28` (negosiasi versi dilakukan SDK).
- **Server**: `byva-brain` v2.0.0, dihosting di Vercel + Postgres (Neon), sebagaimana dicatat pada catatan "Progress byva-brain Vercel".
- **SDK**: digunakan SDK Rust resmi [`rmcp`](https://crates.io/crates/rmcp) v3.12 (fitur `client` + `transport-streamable-http-client-reqwest`). Tidak ada protokol komunikasi buatan sendiri; semua pesan mengikuti skema MCP resmi.

## Struktur proyek

```
byva-compute-agent/
├── Cargo.toml              # dependency: tokio, rmcp, axum, serde, reqwest, tracing, uuid, clap
├── src/
│   ├── main.rs             # CLI (clap) dan pemilihan subcommand
│   ├── lib.rs              # akar library
│   ├── config.rs           # pemuatan dan validasi konfigurasi (.env / environment)
│   ├── client.rs           # adapter MCP: koneksi, retry/reconnect, pembungkus 8 tool notes
│   ├── identity.rs         # tipe AgentId dengan validasi
│   ├── messaging.rs        # envelope pesan, kotak masuk, acknowledgment
│   ├── tasks.rs            # tipe tugas, delegasi, eksekusi bawaan, pelaporan status
│   ├── shared_memory.rs    # memori bersama key-value di atas catatan
│   ├── health.rs           # state kesehatan + endpoint HTTP /health (axum)
│   ├── error.rs            # tipe error terpusat (thiserror) + klasifikasi retryable
│   └── commands/           # lapisan perintah CLI
│       ├── mod.rs          # konteks bersama (Ctx)
│       ├── send.rs         # perintah kirim pesan
│       ├── receive.rs      # polling kotak masuk, proses tugas, daemon serve
│       └── status.rs       # laporan status
├── tests/                  # integrasi terhadap mock MCP server (axum)
├── agents/                 # panduan per agent
├── dokumentasi/            # panduan operasional (Bahasa Indonesia)
├── contoh/                 # contoh perintah
└── deploy/                 # unit systemd + template env server
```

## Model komunikasi

### Konvensi catatan

Semua objek domain disimpan sebagai catatan Byva-Brain dengan tag yang bermakna:

| Objek | Judul catatan | Tag |
|---|---|---|
| Pesan chat | `Pesan/<uuid>` | `byva-compute-agent`, `pesan`, `to-<agent>`, `from-<agent>`, `kind-chat` |
| Tugas | `Tugas/<uuid>` | `byva-compute-agent`, `tugas`, `to-<agent>`, `from-<agent>`, `status-<status>` |
| Memori | `Memori/<kunci>` | `byva-compute-agent`, `memori` |

- **Kotak masuk** seorang agent = daftar catatan bertag `to-<agent-id>` (`list_notes` mendukung filter satu tag).
- Pesan dihapus (`delete_note`) setelah diproses; tugas tidak dihapus melainkan diperbarui statusnya sehingga riwayat laporan tersimpan.
- Catatan yang tidak dapat diurai **tidak** membuat agent crash: dicatat sebagai peringatan terstruktur dan dilewati.

### Tipe data pesan (envelope)

```json
{
  "version": 1,
  "id": "<uuid>",
  "kind": "chat",
  "from": "agent-1",
  "to": "agent-2",
  "sent_at": "2026-11-30T23:00:00+00:00",
  "reply_to": null,
  "body": "isi pesan"
}
```

### Tipe data tugas

```json
{
  "version": 1,
  "id": "<uuid>",
  "title": "uji ping",
  "kind": "ping",
  "payload": {},
  "status": "assigned",
  "assigned_by": "agent-1",
  "assigned_to": "agent-2",
  "created_at": "...",
  "updated_at": "...",
  "result": null
}
```

Siklus status: `assigned → in_progress → completed | failed`. Eksekusi tugas saat ini terbatas pada tiga jenis bawaan yang aman (`echo`, `ping`, `sum`) sehingga tidak ada risiko eksekusi perintah arbitrer; perluasan jenis tugas cukup menambah varian di `tasks.rs`.

### Memori bersama

Key-value sederhana: `memory set/get/delete/list`. Setiap entri menyimpan siapa yang memperbarui dan kapan. Cocok untuk status kecil (string); bukan basis data.

## Ketahanan koneksi

- Semua operasi jaringan **async** (Tokio); tidak ada thread blocking.
- Setiap panggilan tool dibungkus retry dengan **exponential backoff** (default: 5 percobaan, delay 500 ms → maksimum 30 s) hanya untuk kegagalan sementara (jaringan, timeout, 5xx).
- Kegagalan sesi (`404 session expired`) dipulihkan **transparan** oleh transport `rmcp` (`reinit_on_expired_session`): handshake `initialize` diulang dan permintaan dicoba ulang sekali.
- Kegagalan autentikasi (`401/403`) **tidak** diulang — error langsung dilaporkan.
- Proses tidak pernah crash karena koneksi terputus: di mode `serve`, kegagalan siklus hanya dicatat, lalu polling berlanjut pada interval berikutnya.
- Endpoint `/health` (axum) melaporkan status `ok | degraded | error | starting`, waktu sukses terakhir, dan error terakhir — berguna untuk monitoring atau pengecekan systemd.

## Keamanan

- Token hanya lewat variabel lingkungan (`BYVA_TOKEN`) atau `EnvironmentFile` systemd; tidak pernah ada di source code, log, atau dokumentasi.
- Validasi ketat `AgentId` dan kunci memori mencegah injeksi judul catatan.
- Timeout di dua lapis: HTTP client reqwest dan panggilan tool (transport rmcp).

## Kompromi desain yang disengaja

- **Pengiriman pesan at-most-once**: pesan dihapus setelah dibaca. Jika proses mati di antara baca dan hapus, pesan bisa hilang (bukan at-least-once). Untuk kebutuhan dua agent ini kesederhanaan dipilih; riwayat penting sebaiknya lewat tugas (statusnya tersimpan).
- **Pembaruan tugas last-writer-wins**: kedua agent bisa menulis catatan tugas yang sama. Konvensi: *assigner* menulis `assigned`/pembatalan, *assignee* menulis `in_progress`/`completed`/`failed`.
- Tidak ada database lokal; Byva-Brain (Postgres Neon) adalah satu-satunya penyimpanan.
