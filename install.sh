#!/usr/bin/env bash
set -euo pipefail

echo "MintBar derleniyor..."
cargo build --release

mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications"
cp target/release/mintbar "$HOME/.local/bin/mintbar"
chmod +x "$HOME/.local/bin/mintbar"

sed "s|^Exec=mintbar$|Exec=$HOME/.local/bin/mintbar|" mintbar.desktop > "$HOME/.local/share/applications/mintbar.desktop"

echo ""
echo "MintBar kuruldu:"
echo "  İkili dosya : $HOME/.local/bin/mintbar"
echo "  Menü girişi : $HOME/.local/share/applications/mintbar.desktop"
echo ""
echo "Çalıştırmak için: $HOME/.local/bin/mintbar"
echo "Cinnamon panelini geri getirmek için: $HOME/.local/bin/mintbar --geri"
