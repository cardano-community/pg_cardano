#!/bin/bash
# Creates a release archive from the built pg_cardano distribution directory.
# Reads package metadata from Cargo.toml and writes the tar.gz into releases/.

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

CARGO_TOML="$DIR/../Cargo.toml"
if [ ! -f "$CARGO_TOML" ]; then
  echo "Error: Cargo.toml not found at $DIR/../"
  exit 1
fi

in_package=false
PACKAGE_NAME=""
PACKAGE_VERSION=""

while IFS='=' read -r key value; do
  key=$(echo "$key" | xargs)
  value=$(echo "$value" | xargs)

  if [[ "$key" == "[package]" ]]; then
    in_package=true
    continue
  fi

  if [[ "$key" == "["* ]] && [[ "$key" != "[package]" ]]; then
    in_package=false
  fi

  if $in_package; then
    case "$key" in
      "name")
        PACKAGE_NAME=$(echo "$value" | tr -d '"')
        ;;
      "version")
        PACKAGE_VERSION=$(echo "$value" | tr -d '"')
        ;;
    esac
  fi

done < "$CARGO_TOML"

if [ -z "$PACKAGE_NAME" ] || [ -z "$PACKAGE_VERSION" ]; then
  echo "Error: Could not find name or version in the [package] section of Cargo.toml."
  exit 1
fi

echo "Package name: $PACKAGE_NAME"
echo "Package version: $PACKAGE_VERSION"

DISTRO_DIR="$DIR/../pg_cardano"
if [ ! -d "$DISTRO_DIR" ]; then
  echo "Directory pg_cardano not found. Running build.sh..."
  if ! "$BASH" "$DIR/build.sh"; then
    echo "Error: Distribution build failed." >&2
    exit 1
  fi
fi

if [ ! -d "$DISTRO_DIR" ]; then
  echo "Error: Directory pg_cardano not found after build.sh."
  exit 1
fi

# Determine archive name: use first argument if provided, otherwise default
if [ $# -ge 1 ]; then
  ARCHIVE_NAME="$1"
else
  ARCHIVE_NAME="${PACKAGE_NAME}_linux_x64_v${PACKAGE_VERSION}.tar.gz"
fi

RELEASES_DIR="$DIR/../releases"
mkdir -p "$RELEASES_DIR" || exit 1

TEMP_DIR=$(mktemp -d "$RELEASES_DIR/.tmp.XXXXXX") || exit 1
TEMP_ARCHIVE="$TEMP_DIR/$ARCHIVE_NAME"
trap 'rm -f -- "$TEMP_ARCHIVE"; rmdir -- "$TEMP_DIR"' EXIT

DISTRO_NAME=$(basename "$DISTRO_DIR")
if ! tar -czf "$TEMP_ARCHIVE" -C "$DIR/.." "$DISTRO_NAME"; then
  echo "Error: Could not create $ARCHIVE_NAME." >&2
  exit 1
fi

if ! gzip -t "$TEMP_ARCHIVE" || ! tar -tzf "$TEMP_ARCHIVE" "$DISTRO_NAME" > /dev/null; then
  echo "Error: Release archive $ARCHIVE_NAME failed integrity checks." >&2
  exit 1
fi

mv "$TEMP_ARCHIVE" "$RELEASES_DIR/" || exit 1

echo "Archive created and moved to $RELEASES_DIR/${ARCHIVE_NAME}"
