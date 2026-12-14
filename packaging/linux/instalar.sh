#!/usr/bin/env bash
# Instala o Criador de Modelos só para o seu usuário (sem sudo):
#   - executável em ~/.local/bin/criador-modelos
#   - ícone do pelicano no tema de ícones
#   - atalho no menu de aplicativos (GNOME, KDE, etc.)
#
# Uso (na raiz do projeto, depois de `cargo build --release`):
#   ./packaging/linux/instalar.sh
set -euo pipefail

RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$RAIZ/target/release/criador_modelos"
DADOS="${XDG_DATA_HOME:-$HOME/.local/share}"

if [[ ! -x "$BIN" ]]; then
    echo "Executável não encontrado em $BIN"
    echo "Rode antes: cargo build --release"
    exit 1
fi

install -Dm755 "$BIN" "$HOME/.local/bin/criador-modelos"
install -Dm644 "$RAIZ/assets/icon/criador-modelos.png" \
    "$DADOS/icons/hicolor/512x512/apps/criador-modelos.png"
install -Dm644 "$RAIZ/assets/icon/criador-modelos-256.png" \
    "$DADOS/icons/hicolor/256x256/apps/criador-modelos.png"

mkdir -p "$DADOS/applications"
# Exec com caminho absoluto: funciona mesmo se ~/.local/bin não estiver no PATH.
sed "s|^Exec=criador-modelos|Exec=$HOME/.local/bin/criador-modelos|" \
    "$RAIZ/packaging/linux/criador-modelos.desktop" \
    > "$DADOS/applications/criador-modelos.desktop"
chmod 644 "$DADOS/applications/criador-modelos.desktop"

# Atualiza caches (se as ferramentas existirem; não é erro se faltarem).
gtk-update-icon-cache -q -t "$DADOS/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$DADOS/applications" 2>/dev/null || true

echo "Pronto! Procure \"Criador de Modelos\" no menu de aplicativos."
