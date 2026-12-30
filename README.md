# MintBar

**Linux Mint (Cinnamon / X11) için yüzen adalar görev çubuğu.** Saf Rust, Cairo/PangoCairo ve X11 ile yazıldı.

![MintBar](gorseller/baslik.jpg)

Solda sistem göstergeleri (pil, işlemci/ekran kartı sıcaklığı, ses), ortada büyüyen dock ve Başlat menüsü, sağda müzik, indirilenler/dosya rafı ve saat. Araları boş, masaüstün görünür.

> Görseller konsept çizimleridir; Linux Mint temasına ve seçtiğin görünüme göre küçük farklılıklar olabilir.

---

## Özellikler

- **Yüzen adalar:** Koyu, Açık, Cam ve Linux Mint duvar kâğıdından renk alan 4 tema; Yumuşak, Kapsül ve Köşeli 3 köşe biçimi; 7 vurgu rengi.
- **Büyüyen Dock:** Yay fizik motoruyla büyüyen simgeler, sürükle-bırak sıralama, pencere geçişi, tek tıkla sabitleme/kaldırma, çoklu monitör desteği.
- **Linux Mint Başlat Menüsü:** `.desktop` ve Flatpak uygulamalarını otomatik tarar, kategorilere ayırır, Türkçe harf uyumlu anında arama ve güç menüsü (Kilitle, Uyku, Yeniden Başlat, Kapat) sunar.
- **Arama (`Alt + Boşluk`):** Uygulamalar, ev dizini dosyaları, hesap makinesi (`3x5`, `200+%10`), TCMB günlük döviz kurları (`100 dolar`, `50 euro tl`) ve bellek içi pano geçmişi (son 40 metin, şifre yöneticilerini atlar).
- **Ses ve Medya:** PipeWire / PulseAudio (`pactl`) üzerinden tüm ses çıkışları, genel ses ve uygulama başına ses mikseri; MPRIS2 (D-Bus) ile Spotify, Firefox, VLC vb. medya kontrolü.
- **İndirilenler, Dosya Rafı ve Dönüştürücü:** İndirilenleri hızlıca aç, rafa koy, `gio trash` ile güvenle Çöp Kutusu'na gönder; JPG, PNG, resim küçültme, ZIP, `ffmpeg` varsa WebP/MP3/WAV/GIF/video küçültme ve `libreoffice` varsa PDF dönüştürme.
- **Telefonla Wi-Fi Dosya Alışverişi:** Karekod ile aynı Wi-Fi ağındaki telefondan İndirilenler'e dosya al veya raftaki dosyaları telefona gönder.
- **Ekrandan Renk Seçici (`Super + Shift + C`):** Büyüteçle piksel seç, `#RRGGBB` kodunu panoya kopyala.
- **3D Model Önizleme:** `.stl` ve `.3mf` dosyalarını harici program gerektirmeden döndürerek incele.
- **Güvenli Cinnamon Panel Yönetimi:** Açılırken Cinnamon panelini otomatik gizler; MintBar kapanırsa ya da çökerse bekçi süreç (`--bekci`) paneli mutlaka geri getirir.

---

## Kurulum (Linux Mint 21 / 22)

### Gereken paketler

```bash
sudo apt update
sudo apt install build-essential pkg-config \
  libx11-dev libxrandr-dev libxfixes-dev libxrender-dev \
  libcairo2-dev libpango1.0-dev libgdk-pixbuf-2.0-dev
```

İsteğe bağlı araçlar (çoğu Linux Mint'te hazır gelir): `ffmpeg`, `zip`, `curl`, `pulseaudio-utils` (`pactl`), `glib2.0-bin` (`gio`, `gdbus`).

### Derleme ve çalıştırma

```bash
cargo build --release
./target/release/mintbar
```

Sisteme kurmak ve uygulama menüsüne eklemek için:

```bash
chmod +x install.sh
./install.sh
```

### Komut satırı seçenekleri

| Komut | Ne yapar |
|---|---|
| `mintbar` | MintBar'ı başlatır ve Cinnamon panelini geçici gizler |
| `mintbar --panel-tut` | Cinnamon paneline dokunmadan MintBar'ı başlatır |
| `mintbar --geri` | Cinnamon panelini hemen geri getirir |
| `mintbar --help` | Yardım metnini gösterir |

---

## Kısayollar ve Kullanım

| Kısayol / İşlem | Ne yapar |
|---|---|
| `Ctrl + Esc` | Başlat menüsü |
| `Alt + Boşluk` | Arama, hesap, döviz, pano |
| `Super + Shift + C` | Ekrandan renk seç |
| `Esc` | Açık paneli kapat |
| Dock'ta `Ctrl + Tekerlek` | Adaları büyüt / küçült |
| Açık uygulama simgesinde tekerlek | O uygulamanın sesini ayarla |
| Açık uygulama simgesinde orta tık | O uygulamayı sustur / aç |
| Diğer adalarda tekerlek | Genel sesi ayarla |
| MintBar logosuna sağ tık | Ayarlar, tema, akıllı gizlenme, otomatik başlatma, çıkış |

---

## Yapılandırma ve Kaldırma

- Ayarlar: `~/.config/mintbar/settings.conf`
- Otomatik başlatma dosyası: `~/.config/autostart/mintbar.desktop`
- Kapatmak için MintBar logosuna sağ tıkla → **MintBar'ı kapat (Cinnamon'a dön)**.

## Lisans

[MIT](LICENSE)
