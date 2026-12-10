//! Demo sunucuyu ayrı bir süreç olarak çalıştırır: http://127.0.0.1:8088
use rest_helper::demo::*;

fn main() {
    let base = spawn(DEFAULT_ADDR);
    println!("Demo sunucu: {base}");
    println!("  Kullanıcı: {USER} / Parola: {PASS}");
    println!("  POST {base}/login  →  token: {TOKEN}");
    println!(
        "  GET  {base}/me (Bearer), {base}/basic (Basic), {base}/apikey (X-API-Key: {API_KEY})"
    );
    loop {
        std::thread::park();
    }
}
