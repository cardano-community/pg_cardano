#!/bin/bash
# Installs prebuilt pg_cardano extension files for the detected PostgreSQL version.
# Copies SQL/control files and shared libraries into PostgreSQL system directories using sudo.


if [[ $# == 1 && ( $1 == -h || $1 == --help ) ]]; then
  cat <<'HELP'
Install prebuilt pg_cardano files for one PostgreSQL server.

Usage
  ./install.sh [--pg-version MAJOR]
  ./install.sh (-h | --help)

If the installer finds one PostgreSQL installation, it selects it automatically.
If it finds several, enter a menu number to select one or press q to cancel.

Options
  --pg-version MAJOR  Skip the menu and select a PostgreSQL major version.
                      Exactly one installation must match.
  -h, --help          Show this help and exit.

Automation example
  ./install.sh --pg-version 17

For unattended runs, make sure sudo can run without a password prompt.
HELP
  exit 0
fi

BOLD=$(tput bold)
RESET=$(tput sgr0)
YELLOW=$(tput setaf 3)
GREEN=$(tput setaf 2)
BLUE=$(tput setaf 4)
RED=$(tput setaf 1)

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"


if [[ "$OSTYPE" == "darwin"* ]]; then
  if ! command -v pg_config &> /dev/null; then
    BREW_PREFIX=$(brew --prefix postgresql 2>/dev/null || true)
    if [[ -n "$BREW_PREFIX" && -x "$BREW_PREFIX/bin/pg_config" ]]; then
      export PATH="$BREW_PREFIX/bin:$PATH"
      echo "${BOLD}${BLUE}Using pg_config from: $BREW_PREFIX/bin/pg_config${RESET}"
    fi
  fi
fi


if ! command -v pg_config &> /dev/null; then
  echo "${BOLD}${RED}Error: pg_config not found.${RESET}"
  echo "${BOLD}${YELLOW}Please ensure PostgreSQL is installed.${RESET}"
  if [[ "$OSTYPE" == "darwin"* ]]; then
    echo ""
    echo "To install it on macOS, run:"
    echo "  ${BOLD}brew install postgresql${RESET}"
  fi
  exit 1
fi


get_pg_config_value() {
  local key="$1"
  "$PG_CONFIG" | grep "$key" | cut -d '=' -f 2 | xargs
}

# Description : Exit with error message
#             : $1 = Error message we'd like to display before exiting (function will pre-fix 'ERROR: ' to the argument)
err_exit() {
  printf "${BOLD}${RED}ERROR: %s${RESET}\n" "$1" >&2
  echo "Exiting..." >&2
  exit 1
}

if (( $# )) && [[ $# != 2 || $1 != --pg-version || -z $2 || $2 == *[!0-9]* ]]; then
  err_exit "Invalid arguments. Run $0 --help for usage."
fi

PG_BIN=$(pg_config --bindir) || err_exit "Failed to detect PostgreSQL bin directory"
PG_ROOT=$(dirname "$(dirname "$PG_BIN")")
installed=()
for config in "$PG_ROOT"/*/bin/pg_config; do
  [[ -x "$config" && -x "${config%/*}/postgres" ]] || continue
  installed+=("$config")
done
(( ${#installed[@]} )) || installed=(pg_config)

configs=()
versions=()
for config in "${installed[@]}"; do
  version=$("$config" --version | awk '{print $2}' | cut -d. -f1)
  bin="./bin/pg$version"
  [[ -d "$bin" ]] || bin="$DIR/../pg_cardano/bin/pg$version"
  [[ -s "$bin/pg_cardano.so" || -s "$bin/pg_cardano.dylib" ]] || continue
  configs+=("$config")
  versions+=("$version")
done
(( ${#configs[@]} )) || err_exit "No pg_cardano binaries are available for the installed PostgreSQL versions."

PG_CONFIG=""
if [[ $1 == --pg-version ]]; then
  for i in "${!versions[@]}"; do
    [[ ${versions[i]} == "$2" ]] || continue
    [[ -z "$PG_CONFIG" ]] || err_exit "Multiple installations of PostgreSQL $2 found. Run without --pg-version to select one."
    PG_CONFIG=${configs[i]}
  done
  [[ -n "$PG_CONFIG" ]] || err_exit "No matching PostgreSQL $2 installation and pg_cardano binary found."
elif (( ${#configs[@]} == 1 )); then
  PG_CONFIG=${configs[0]}
else
  echo "Multiple PostgreSQL versions found. Choose the version to install pg_cardano for:"
  PS3="Enter a menu number (q to cancel): "
  select version in "${versions[@]}"; do
    [[ $REPLY == q || $REPLY == Q ]] && exit 0
    if [[ -n "$version" ]]; then
      PG_CONFIG=${configs[REPLY-1]}
      break
    fi
    echo "Invalid selection. Try again."
  done
  [[ -n "$PG_CONFIG" ]] || err_exit "No selection. Use --pg-version MAJOR for non-interactive installation."
fi

PG_VERSION=$(get_pg_config_value "VERSION" | awk '{print $2}' | cut -d'.' -f1)
SHAREDIR=$(get_pg_config_value "SHAREDIR")
PKGLIBDIR=$(get_pg_config_value "PKGLIBDIR")

echo "${BOLD}${YELLOW}Detected PostgreSQL major version: $PG_VERSION${RESET}"
echo "${BOLD}${YELLOW}Detected SHAREDIR: $SHAREDIR${RESET}"
echo "${BOLD}${YELLOW}Detected PKGLIBDIR: $PKGLIBDIR${RESET}"

if [ -z "$PG_VERSION" ] || [ -z "$SHAREDIR" ] || [ -z "$PKGLIBDIR" ]; then
  err_exit "Failed to detect PostgreSQL paths via pg_config"
fi

BIN_DIR="./bin/pg$PG_VERSION"
MIGRATIONS_DIR="./migrations"

if [ ! -d "$BIN_DIR" ]; then
  BIN_DIR="$DIR/../pg_cardano/bin/pg$PG_VERSION"
  MIGRATIONS_DIR="$DIR/../pg_cardano/migrations"
fi

[ -d "$BIN_DIR" ] || err_exit "Directory with pre-built extension for PostgreSQL $PG_VERSION not found."

echo "${BOLD}${GREEN}Found extension directory: $BIN_DIR${RESET}"
echo "${BOLD}${BLUE}Now copying files to system directories. You may be prompted for your password.${RESET}"

sudo mkdir -p "$SHAREDIR/extension" "$PKGLIBDIR" || err_exit "Failed to create target directories"

sudo cp "$MIGRATIONS_DIR"/*.control "$SHAREDIR/extension/" 2>/dev/null || err_exit "Failed to copy control files"
sudo cp "$MIGRATIONS_DIR"/*.sql "$SHAREDIR/extension/" 2>/dev/null || err_exit "Failed to copy SQL files"

# Replace each library atomically without overwriting a mapped file.
tmp_library=""
trap 'if [[ -n "$tmp_library" ]]; then sudo rm -f "$tmp_library"; fi' EXIT
trap 'exit 1' HUP INT TERM
for file in "$BIN_DIR"/*; do
  library=${file##*/}
  tmp_library=$(sudo mktemp "$PKGLIBDIR/.$library.XXXXXXXX") || err_exit "Failed to stage $library"
  sudo install -m 0755 "$file" "$tmp_library" || err_exit "Failed to copy $library"
  sudo mv -f "$tmp_library" "$PKGLIBDIR/$library" || err_exit "Failed to replace $library"
  tmp_library=""
done

echo "${BOLD}${GREEN}========================================${RESET}"
echo "${BOLD}${GREEN}EXTENSION PG_CARDANO IS READY TO USE!${RESET}"
echo "${BOLD}${GREEN}========================================${RESET}"

echo ""
echo "1) To create the extension, run in psql:"
echo "   ${BOLD}CREATE EXTENSION pg_cardano;${RESET}"

echo ""
echo "2) To update an existing extension, open a new database connection and run:"
echo "   ${BOLD}ALTER EXTENSION pg_cardano UPDATE;${RESET}"

echo ""
echo "For more info:"
echo "   ${BLUE}https://github.com/cardano-community/pg_cardano/blob/master/README.md${RESET}"
