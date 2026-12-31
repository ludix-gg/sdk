# shellcheck shell=bash
# Sourced by ldx-dist.sh and ldx-dist-mac.sh: the hosts a build is for, fixed when it is compiled.
#   ldx_env production|dev   exports the LUDIX_* build constants (none for production: ldx's defaults); sets cdn, api
#   ldx_metadata             sets crate_version and target_dir from cargo
ldx_env() {
  case "$1" in
    production)
      unset LUDIX_API_URL LUDIX_CDN_URL LUDIX_CONSOLE_URL
      cdn="https://cdn.ludix.gg"
      api="https://api.ludix.gg"
      ;;
    dev)
      export LUDIX_API_URL="https://ludix-api.dev.xpo"
      export LUDIX_CDN_URL="https://ludix-cdn.dev.xpo"
      export LUDIX_CONSOLE_URL="https://ludix-console.dev.xpo"
      cdn="$LUDIX_CDN_URL"
      api="$LUDIX_API_URL"
      ;;
    *) echo "--env must be production or dev" >&2; exit 2 ;;
  esac
}

ldx_metadata() {
  local metadata
  metadata="$(cargo metadata --format-version 1 --no-deps)"
  crate_version="$(printf '%s' "$metadata" | grep -o '"name":"ludix-cli","version":"[^"]*"' | sed 's/.*"version":"\([^"]*\)"/\1/')"
  target_dir="$(printf '%s' "$metadata" | grep -o '"target_directory":"[^"]*"' | sed 's/.*:"\(.*\)"/\1/' | sed 's#\\\\#/#g')"
  [[ -n "$crate_version" && -n "$target_dir" ]] || { echo "could not read the ludix-cli version or target dir from cargo metadata" >&2; exit 1; }
}
