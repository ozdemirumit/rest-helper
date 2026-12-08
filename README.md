# rest-helper

Rust ile yazılmış, masaüstünde çalışan bir REST API test aracı. Arayüz [egui/eframe](https://github.com/emilk/egui), HTTP istemcisi [reqwest](https://github.com/seanmonstar/reqwest).

![Giriş yapıp token ile istek](docs/giris-token.png)

## Neler yapabilir

- **İstek gönderme:** GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS; sorgu parametreleri, başlıklar, gövde (JSON, düz metin, form-urlencoded). JSON gövdesi canlı doğrulanır, tek tıkla biçimlendirilir.
- **Yanıt görüntüleme:** durum kodu (renkli), süre, boyut, girintili JSON gövde, yanıt başlıkları, ham gövde ve **gönderilen isteğin tam hali** (hangi `Authorization` başlığı gitti, görebilirsiniz).
- **Kimlik doğrulama:**
  - Kullanıcı adı / parola (HTTP Basic)
  - Bearer token (ön eki değiştirilebilir)
  - API anahtarı (başlıkta ya da sorgu parametresinde)
  - **Giriş + token:** bir giriş uç noktasına kullanıcı adı/parolayı JSON ya da form (OAuth2 password) olarak gönderir, yanıttan token'ı alır (`access_token`, `data.token`, `items.0.jwt` gibi bir yol ya da `header:X-Auth-Token`) ve sonraki isteklerde Bearer olarak kullanır. Token boşsa **Gönder** otomatik olarak önce giriş yapar.
  - Alınan token `{{token}}` değişkenine de yazılır; diğer isteklerde kullanılabilir. JWT ise içeriği (ve süre bitişi) gösterilir.
- **Kimlik testi:** tek tuşla uç noktanın kimlik doğrulamasını sınar: kimlik bilgisi olmadan, yanlış parola, var olmayan kullanıcı, bozuk/rastgele token, yanlış API anahtarı (hepsinde 401/403 beklenir) ve doğru bilgiler (2xx beklenir). Korumasız bir uç nokta **DİKKAT** olarak işaretlenir.
  ![Kimlik testi](docs/kimlik-testi.png)
- **Ortam değişkenleri:** `{{base}}/kullanicilar` gibi; URL, başlık, gövde ve kimlik alanlarında çalışır.
- **Kayıtlı istekler ve geçmiş:** istekleri adıyla kaydedin, son 100 isteğe geri dönün. Ayarlar ve listeler uygulama kapanınca saklanır. Geçmişe ve otomatik kayda parola/token yazılmaz (Ayarlar'dan açılabilir).
- **cURL olarak kopyala**, zaman aşımı, yönlendirme ve kendinden imzalı sertifikaları kabul etme ayarları.

## Çalıştırma

[Rust](https://rustup.rs) kurulu olmalı (1.95 ya da daha yeni).

```bash
cargo run --release
```

Windows, macOS ve Linux'ta çalışır. Linux'ta X11 ya da Wayland ve OpenGL gerekir.

Hazır derlenmiş dosyalar: GitHub'da **Actions → CI → son çalışma → Artifacts** altında her işletim sistemi için `rest-helper-<OS>`.

## Demo sunucu ile deneme

Kimlik doğrulama özelliklerini denemek için küçük bir yerel sunucu var:

```bash
cargo run --example demo_server
```

`http://127.0.0.1:8088` adresinde açılır; kullanıcı `admin`, parola `secret`:

| Uç nokta | Ne ister |
|---|---|
| `GET /public` | hiçbir şey |
| `POST /login` | JSON ya da form: `username`, `password` → `{"access_token": "..."}` |
| `GET /me` | `Authorization: Bearer <token>` |
| `GET /basic` | Basic `admin:secret` |
| `GET /apikey` | `X-API-Key: demo-key-123` ya da `?api_key=demo-key-123` |
| `* /echo` | isteği geri döndürür |

Uygulama ilk açılışta bu sunucuya yönelik örnek isteklerle ve `base = http://127.0.0.1:8088` değişkeniyle gelir.

## Geliştirme

```bash
cargo test     # çekirdek birim testleri + demo sunucuya karşı uçtan uca testler
cargo clippy --all-targets
```

- `src/core.rs`: arayüzden bağımsız HTTP çekirdeği (istek hazırlama, değişkenler, giriş/token, kimlik testi)
- `src/app.rs`: egui arayüzü
- `examples/demo_server.rs`: test sunucusu
