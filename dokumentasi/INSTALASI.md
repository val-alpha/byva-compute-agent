# Instalasi byva-compute-agent

Panduan instalasi pada cloud server Linux (Ubuntu/Debian dan turunannya).

## 1. Install Rust

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
source "$HOME/.cargo/env"
rustc --version
```

Minimal Rust **1.90** (edition 2024). Alternatif pada Ubuntu 24.04+: `sudo apt install rustc-1.90 cargo-1.90` (nama paket menyesuaikan distro).

> Build toolchain C (`gcc`, `build-essential`) tidak diperlukan karena TLS memakai **rustls** murni Rust, bukan OpenSSL.

## 2. Clone dan build

```bash
git clone https://github.com/val-alpha/byva-compute-agent.git
cd byva-compute-agent
cargo build --release
```

Verifikasi binary:

```bash
./target/release/byva-compute-agent --help
```

Binary hasil `cargo build --release` bersifat statis terhadap dependency TLS (rustls) dan hanya bergantung pada libc standar, sehingga dapat disalin ke server Linux x86_64 lain dengan musl/glibc yang umum. Untuk portabilitas maksimum, build dengan target musl:

```bash
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
# hasil: target/x86_64-unknown-linux-musl/release/byva-compute-agent (statis penuh)
```

## 3. Pasang binary dan konfigurasi

```bash
sudo install -m 0755 target/release/byva-compute-agent /usr/local/bin/
sudo mkdir -p /etc/byva
sudo cp deploy/env.example /etc/byva/byva.env
sudo chmod 600 /etc/byva/byva.env
sudo nano /etc/byva/byva.env   # isi BYVA_MCP_URL, BYVA_TOKEN, AGENT_ID
```

## 4. Pasang service systemd

```bash
sudo cp deploy/byva-compute-agent.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now byva-compute-agent
```

Unit systemd ini:

- menjalankan bridge otomatis **saat server boot** (`WantedBy=multi-user.target`, `After=network-online.target`);
- **memulai ulang proses otomatis** ketika gagal (`Restart=always`, jeda 5 detik);
- membatasi hak akses (user khusus, proteksi filesystem).

Perintah operasional:

```bash
systemctl status byva-compute-agent      # status
journalctl -u byva-compute-agent -f      # log terstruktur
sudo systemctl restart byva-compute-agent
```

## 5. Verifikasi

```bash
# cek koneksi manual (membaca /etc/byva/byva.env tidak otomatis di shell,
# gunakan set -a untuk memuat env file saat menguji manual)
set -a; source /etc/byva/byva.env; set +a
byva-compute-agent check
curl -s http://127.0.0.1:8080/health
```

`/health` mengembalikan JSON status: `ok` (terhubung), `degraded` (terhubung namun ada error sebelumnya), `error` (terputus), atau `starting`.

## 6. Menjalankan dua agent di satu mesin (opsional, untuk uji)

Dua proses dengan `AGENT_ID` berbeda dapat berjalan di satu mesin selama `HEALTH_BIND_ADDR` berbeda:

```bash
AGENT_ID=agent-1 HEALTH_BIND_ADDR=127.0.0.1:8081 ./target/release/byva-compute-agent serve &
AGENT_ID=agent-2 HEALTH_BIND_ADDR=127.0.0.1:8082 ./target/release/byva-compute-agent serve &
```
