#!/usr/bin/env bash
# Creates a throwaway home folder with a few organised folders, so Cubby can
# be tried without touching your real files.
#
#   scripts/sandbox.sh            # (re)create it
#   HOME=/tmp/cubby-sandbox cubby # run Cubby inside it
set -euo pipefail

H=/tmp/cubby-sandbox
rm -rf "${H:?}"
mkdir -p "$H"/{Downloads,Desktop,.config} "$H/Documents/Logica" "$H/Documents/SO" "$H/Documents/Estructura de Datos/Tema4"

cat > "$H/.config/user-dirs.dirs" <<'DIRS'
XDG_DOWNLOAD_DIR="$HOME/Downloads"
XDG_DESKTOP_DIR="$HOME/Desktop"
XDG_DOCUMENTS_DIR="$HOME/Documents"
DIRS

# Each file has its own content, so none of them is a duplicate of another.
fill() { local dir=$1; shift; for n in "$@"; do echo "$n" > "$dir/$n"; done; }
fill "$H/Documents/Logica" "logica tema1.pdf" "logica tema2.pdf" "ejercicios logica.pdf" "Casos 24.pdf"
fill "$H/Documents/SO" "so tema1.pdf" "so practica.pdf" "so examen.pdf"
fill "$H/Documents/Estructura de Datos/Tema4" "ArbolBinario.java" "ArbolBusqueda.java" "Arboles.hs" "Tema4.pdf"

echo "Sandbox ready at $H"
echo "Run Cubby in it with:   HOME=$H cubby"
