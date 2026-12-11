#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=scripts/lib-macos-codesign.sh
source "$SCRIPT_DIR/lib-macos-codesign.sh"

ACTION="${1:-}"
GITHUB_OUT="${GITHUB_OUTPUT:-/dev/null}"
TEMP_ROOT="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
JOB_TAG="${GITHUB_RUN_ID:-local}-${GITHUB_JOB:-macos}"
SIGNING_DIR="${CODESIGN_SIGNING_DIR:-$TEMP_ROOT/saier-signing-${JOB_TAG}}"
KC_PATH="${CODESIGN_KEYCHAIN:-$SIGNING_DIR/saier-signing.keychain-db}"
P12_PATH="$SIGNING_DIR/saier-signing-cert.p12"

emit_output() {
  local key="$1"
  local val="$2"
  printf '%s=%s\n' "$key" "$val" >> "$GITHUB_OUT"
}

cleanup_signing_dir() {
  if [[ -f "$KC_PATH" ]]; then
    security delete-keychain "$KC_PATH" >/dev/null 2>&1 || rm -f "$KC_PATH"
  fi
  if [[ -d "$SIGNING_DIR" ]]; then
    rm -rf "$SIGNING_DIR"
  fi
}

case "$ACTION" in
  setup)
    HAS_CERT=0
    HAS_PASS=0
    [[ -n "${MACOS_CERT_P12_BASE64:-}" ]] && HAS_CERT=1
    [[ -n "${MACOS_CERT_PASSWORD:-}" ]] && HAS_PASS=1

    if [[ "$HAS_CERT" -ne "$HAS_PASS" ]]; then
      echo "Error: incomplete macOS signing configuration — both MACOS_CERT_P12_BASE64 and MACOS_CERT_PASSWORD must be set together." >&2
      exit 1
    fi

    if [[ "$HAS_CERT" -eq 0 ]]; then
      if [[ "${REQUIRE_MACOS_SIGNING:-}" == "true" ]]; then
        echo "Error: RELEASE_REQUIRE_MACOS_SIGNING=true, but MACOS_CERT_P12_BASE64 / MACOS_CERT_PASSWORD secrets are missing." >&2
        exit 1
      fi
      echo "macOS Developer ID certificate secrets not configured; proceeding with ad-hoc (unsigned MVP) bundle."
      emit_output "signed" "false"
      emit_output "notarized" "false"
      emit_output "identity" "-"
      emit_output "keychain" ""
      emit_output "signing_dir" ""
      exit 0
    fi

    # Validate notarization requirement early before importing secrets.
    WILL_NOTARIZE="false"
    if saier_has_notary_credentials; then
      WILL_NOTARIZE="true"
    elif [[ "${REQUIRE_MACOS_SIGNING:-}" == "true" ]]; then
      echo "Error: RELEASE_REQUIRE_MACOS_SIGNING=true, but Apple notarization credentials are missing." >&2
      echo "Set APPLE_API_KEY_P8_BASE64 + APPLE_API_KEY_ID + APPLE_API_ISSUER_ID (recommended) or APPLE_ID + APPLE_TEAM_ID + APPLE_APP_SPECIFIC_PASSWORD." >&2
      exit 1
    fi

    trap 'cleanup_signing_dir' EXIT

    cleanup_signing_dir
    mkdir -p "$SIGNING_DIR"
    chmod 700 "$SIGNING_DIR"

    KC_PASS="$(openssl rand -hex 24)"
    echo "::add-mask::$KC_PASS"

    (
      umask 077
      printf '%s' "$MACOS_CERT_P12_BASE64" | tr -d '\r\n ' | base64 --decode > "$P12_PATH"
    )
    chmod 600 "$P12_PATH"

    security create-keychain -p "$KC_PASS" "$KC_PATH"
    security set-keychain-settings -lut 21600 "$KC_PATH"
    security unlock-keychain -p "$KC_PASS" "$KC_PATH"
    security import "$P12_PATH" \
      -P "$MACOS_CERT_PASSWORD" \
      -T /usr/bin/codesign \
      -T /usr/bin/security \
      -t cert \
      -f pkcs12 \
      -k "$KC_PATH"
    rm -f "$P12_PATH"

    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$KC_PASS" "$KC_PATH" >/dev/null

    # Preserve existing search keychains while prepending our ephemeral signing keychain.
    EXISTING_KEYCHAINS=()
    while IFS= read -r kc; do
      kc="$(printf '%s' "$kc" | sed -E 's/^[[:space:]]*"?([^"]+)"?[[:space:]]*$/\1/')"
      [[ -n "$kc" && "$kc" != "$KC_PATH" ]] && EXISTING_KEYCHAINS+=("$kc")
    done < <(security list-keychains -d user)
    security list-keychains -d user -s "$KC_PATH" "${EXISTING_KEYCHAINS[@]+"${EXISTING_KEYCHAINS[@]}"}"

    AVAILABLE_IDENTITIES="$(security find-identity -v -p codesigning "$KC_PATH" \
      | sed -nE 's/.*"((Developer ID Application:[^"]+))".*/\1/p' || true)"

    RESOLVED_IDENTITY=""
    if [[ -n "${MACOS_SIGN_IDENTITY:-}" ]]; then
      if [[ "$MACOS_SIGN_IDENTITY" == "-" || "$MACOS_SIGN_IDENTITY" != Developer\ ID\ Application:* ]]; then
        echo "Error: MACOS_SIGN_IDENTITY must be a 'Developer ID Application: ...' identity (got '$MACOS_SIGN_IDENTITY')." >&2
        exit 1
      fi
      if ! printf '%s\n' "$AVAILABLE_IDENTITIES" | grep -Fxq "$MACOS_SIGN_IDENTITY"; then
        echo "Error: configured MACOS_SIGN_IDENTITY was not found among valid signing identities in the imported keychain." >&2
        security find-identity -v -p codesigning "$KC_PATH" >&2 || true
        exit 1
      fi
      RESOLVED_IDENTITY="$MACOS_SIGN_IDENTITY"
    else
      RESOLVED_IDENTITY="$(printf '%s\n' "$AVAILABLE_IDENTITIES" | head -n 1)"
    fi

    if [[ -z "$RESOLVED_IDENTITY" ]]; then
      echo "Error: no valid 'Developer ID Application' signing identity found in imported certificate." >&2
      security find-identity -v -p codesigning "$KC_PATH" >&2 || true
      exit 1
    fi

    trap - EXIT
    echo "Configured ephemeral macOS signing keychain ($KC_PATH) with identity: $RESOLVED_IDENTITY (notarize: $WILL_NOTARIZE)"
    emit_output "signed" "true"
    emit_output "notarized" "$WILL_NOTARIZE"
    emit_output "identity" "$RESOLVED_IDENTITY"
    emit_output "keychain" "$KC_PATH"
    emit_output "signing_dir" "$SIGNING_DIR"
    ;;

  cleanup)
    cleanup_signing_dir
    echo "Cleaned up ephemeral macOS signing directory ($SIGNING_DIR)."
    ;;

  *)
    echo "Usage: $0 <setup|cleanup>" >&2
    exit 2
    ;;
esac
