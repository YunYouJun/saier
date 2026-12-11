#!/usr/bin/env bash
# Shared Apple Developer ID signing, Hardened Runtime, notarization, and stapling helpers
# for macOS .app / .zip / .dmg release bundling.

saier_is_developer_id_signing() {
  local identity="${1:-}"
  [[ -n "$identity" && "$identity" != "-" ]]
}

# Derives a strict Apple numeric bundle version (MAJOR.MINOR.PATCH) from a SemVer string
# while keeping the full SemVer for SAIER_STUDIO_VERSION / updater comparisons.
saier_derive_bundle_short_version() {
  local raw="${1:-0.1.0}"
  local core="${raw#studio-v}"
  core="${core#v}"
  core="${core%%[-+]*}"
  if [[ "$core" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    printf '%s' "$core"
  else
    echo "Error: cannot derive numeric Apple bundle version from '$raw'" >&2
    exit 2
  fi
}

saier_has_notary_credentials() {
  if [[ -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
    return 0
  fi
  if [[ ( -n "${APPLE_API_KEY_PATH:-}" || -n "${APPLE_API_KEY_P8_BASE64:-}" ) && -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]]; then
    return 0
  fi
  if [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
    return 0
  fi
  return 1
}

saier_should_notarize() {
  local identity="${1:-}"
  if [[ "${MACOS_NOTARIZE:-}" == "0" || "${MACOS_NOTARIZE:-}" == "false" ]]; then
    return 1
  fi
  if [[ "${MACOS_NOTARIZE:-}" == "1" || "${MACOS_NOTARIZE:-}" == "true" ]]; then
    if ! saier_is_developer_id_signing "$identity"; then
      echo "Error: MACOS_NOTARIZE is enabled, but CODESIGN_IDENTITY is not a Developer ID Application identity (got '${identity:-<empty>}')." >&2
      exit 1
    fi
    if ! saier_has_notary_credentials; then
      echo "Error: MACOS_NOTARIZE is enabled, but no notarytool credentials were configured." >&2
      echo "Configure NOTARY_KEYCHAIN_PROFILE, App Store Connect API key (APPLE_API_KEY_P8_BASE64 / APPLE_API_KEY_PATH + APPLE_API_KEY_ID + APPLE_API_ISSUER_ID), or APPLE_ID + APPLE_TEAM_ID + APPLE_APP_SPECIFIC_PASSWORD." >&2
      exit 1
    fi
    return 0
  fi
  if ! saier_is_developer_id_signing "$identity"; then
    return 1
  fi
  saier_has_notary_credentials
}

# Signs nested Mach-O binaries / frameworks depth-first (inside-out) and then the .app bundle.
# Args: <app_dir> <codesign_identity> <entitlements_plist>
saier_sign_app_bundle() {
  local app_dir="$1"
  local identity="${2:--}"
  local entitlements_plist="$3"

  if ! command -v codesign >/dev/null 2>&1; then
    echo "Warning: codesign not found; skipping signing for $app_dir" >&2
    return 0
  fi

  local -a extra_keychain_args=()
  if [[ -n "${CODESIGN_KEYCHAIN:-}" ]]; then
    extra_keychain_args=(--keychain "$CODESIGN_KEYCHAIN")
  fi

  if saier_is_developer_id_signing "$identity"; then
    if [[ ! -f "$entitlements_plist" ]]; then
      echo "Error: entitlements file not found at $entitlements_plist" >&2
      exit 1
    fi
    plutil -lint "$entitlements_plist" >/dev/null

    # Depth-first inside-out signing so binaries inside versioned frameworks are sealed before their parent .framework.
    if [[ -d "$app_dir/Contents/Frameworks" ]]; then
      while IFS= read -r -d '' nested; do
        codesign --force --timestamp --options runtime \
          "${extra_keychain_args[@]+"${extra_keychain_args[@]}"}" \
          --sign "$identity" "$nested"
      done < <(find "$app_dir/Contents/Frameworks" -depth \( -name "*.dylib" -o -name "*.so" -o -name "*.framework" \) -print0)
    fi

    codesign --force --timestamp --options runtime \
      --entitlements "$entitlements_plist" \
      "${extra_keychain_args[@]+"${extra_keychain_args[@]}"}" \
      --sign "$identity" "$app_dir"

    codesign --verify --deep --strict --verbose=2 "$app_dir"
  else
    # Local ad-hoc signing for development / unsigned MVP testing.
    if [[ -d "$app_dir/Contents/Frameworks" ]]; then
      while IFS= read -r -d '' nested; do
        codesign --force --sign - "$nested"
      done < <(find "$app_dir/Contents/Frameworks" -depth \( -name "*.dylib" -o -name "*.so" -o -name "*.framework" \) -print0)
    fi
    codesign --force --deep --sign - "$app_dir"
  fi
}

# Signs a packaged .dmg with Developer ID (no-op for ad-hoc builds).
# Args: <dmg_path> <codesign_identity>
saier_sign_dmg() {
  local dmg_path="$1"
  local identity="${2:--}"

  if ! saier_is_developer_id_signing "$identity"; then
    return 0
  fi

  local -a extra_keychain_args=()
  if [[ -n "${CODESIGN_KEYCHAIN:-}" ]]; then
    extra_keychain_args=(--keychain "$CODESIGN_KEYCHAIN")
  fi

  codesign --force --timestamp \
    "${extra_keychain_args[@]+"${extra_keychain_args[@]}"}" \
    --sign "$identity" "$dmg_path"
  codesign --verify --verbose=2 "$dmg_path"
}

# Submits a .zip or .dmg to Apple's notary service with a bounded wait timeout.
# Args: <artifact_path> <tmp_dir>
saier_notarize_artifact() {
  local artifact_path="$1"
  local tmp_dir="$2"

  if ! xcrun --find notarytool >/dev/null 2>&1; then
    echo "Error: xcrun notarytool is required for macOS notarization." >&2
    exit 1
  fi

  local -a auth_args=()
  local temp_key_file=""

  if [[ -n "${NOTARY_KEYCHAIN_PROFILE:-}" ]]; then
    auth_args=(--keychain-profile "$NOTARY_KEYCHAIN_PROFILE")
    if [[ -n "${CODESIGN_KEYCHAIN:-}" ]]; then
      auth_args+=(--keychain "$CODESIGN_KEYCHAIN")
    fi
  elif [[ ( -n "${APPLE_API_KEY_PATH:-}" || -n "${APPLE_API_KEY_P8_BASE64:-}" ) && -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]]; then
    local key_path="${APPLE_API_KEY_PATH:-}"
    if [[ -z "$key_path" ]]; then
      temp_key_file="$tmp_dir/AuthKey_${APPLE_API_KEY_ID}.p8"
      (
        umask 077
        printf '%s' "$APPLE_API_KEY_P8_BASE64" | tr -d '\r\n ' | base64 --decode > "$temp_key_file"
      )
      chmod 600 "$temp_key_file"
      key_path="$temp_key_file"
    fi
    auth_args=(--key "$key_path" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER_ID")
  elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
    auth_args=(--apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_SPECIFIC_PASSWORD")
  else
    echo "Error: no valid Apple notarization credentials found." >&2
    exit 1
  fi

  local wait_timeout="${NOTARY_WAIT_TIMEOUT:-15m}"
  local artifact_name
  artifact_name="$(basename "$artifact_path")"
  echo "Submitting ${artifact_name} to Apple notarization service (timeout=${wait_timeout})..."
  local result_json="$tmp_dir/notary-result-${artifact_name}.json"
  local rc=0
  xcrun notarytool submit "$artifact_path" \
    "${auth_args[@]}" \
    --wait \
    --timeout "$wait_timeout" \
    --output-format json > "$result_json" || rc=$?

  local status=""
  local submission_id=""
  if [[ -s "$result_json" ]]; then
    status="$(plutil -extract status raw -o - "$result_json" 2>/dev/null || true)"
    submission_id="$(plutil -extract id raw -o - "$result_json" 2>/dev/null || true)"
  fi

  if [[ -n "$submission_id" ]]; then
    echo "Notarization submission ID for $(basename "$artifact_path"): ${submission_id} (status=${status:-unknown})"
  fi

  if [[ "$rc" -ne 0 || "$status" != "Accepted" ]]; then
    echo "Error: Apple notarization failed for $(basename "$artifact_path") (exit=${rc}, status=${status:-unknown}, id=${submission_id:-unknown})." >&2
    if [[ -n "$submission_id" ]]; then
      echo "--- notarytool log (${submission_id}) ---" >&2
      xcrun notarytool log "$submission_id" "${auth_args[@]}" >&2 || true
    elif [[ -s "$result_json" ]]; then
      cat "$result_json" >&2
    fi
    if [[ -n "$temp_key_file" ]]; then
      rm -f "$temp_key_file"
    fi
    exit 1
  fi

  if [[ -n "$temp_key_file" ]]; then
    rm -f "$temp_key_file"
  fi
  echo "Notarization accepted for $(basename "$artifact_path") (id=${submission_id})."
}

# Notarizes an .app bundle via temporary zip, staples the ticket onto the .app, and verifies Gatekeeper.
# Args: <app_dir> <tmp_dir>
saier_notarize_and_staple_app() {
  local app_dir="$1"
  local tmp_dir="$2"

  local submit_zip="$tmp_dir/notarize-app-submit.zip"
  rm -f "$submit_zip"
  ditto -c -k --sequesterRsrc --keepParent "$app_dir" "$submit_zip"
  saier_notarize_artifact "$submit_zip" "$tmp_dir"
  rm -f "$submit_zip"

  xcrun stapler staple -v "$app_dir"
  xcrun stapler validate -v "$app_dir"
  spctl --assess --type exec --verbose=2 "$app_dir"
}

# Notarizes a signed .dmg, staples the ticket onto the .dmg, and verifies Gatekeeper.
# Args: <dmg_path> <tmp_dir>
saier_notarize_and_staple_dmg() {
  local dmg_path="$1"
  local tmp_dir="$2"

  saier_notarize_artifact "$dmg_path" "$tmp_dir"
  xcrun stapler staple -v "$dmg_path"
  xcrun stapler validate -v "$dmg_path"
  spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg_path"
}

# Extracts the final .zip archive into a temporary folder and verifies the bundle seal & ticket.
# Args: <zip_path> <tmp_dir> <do_notarize>
saier_verify_packaged_zip() {
  local zip_path="$1"
  local tmp_dir="$2"
  local do_notarize="${3:-0}"

  local verify_dir="$tmp_dir/verify-zip"
  rm -rf "$verify_dir"
  mkdir -p "$verify_dir"
  ditto -x -k "$zip_path" "$verify_dir"
  local extracted_app
  extracted_app="$(find "$verify_dir" -maxdepth 2 -name "*.app" -print -quit)"
  if [[ -z "$extracted_app" ]]; then
    echo "Error: no .app bundle found after extracting $zip_path" >&2
    exit 1
  fi
  codesign --verify --deep --strict --verbose=2 "$extracted_app"
  if [[ "$do_notarize" -eq 1 ]]; then
    xcrun stapler validate -v "$extracted_app"
    spctl --assess --type exec --verbose=2 "$extracted_app"
  fi
  rm -rf "$verify_dir"
}

# Mounts the final .dmg read-only and verifies the contained .app bundle seal & ticket.
# Args: <dmg_path> <tmp_dir> <do_notarize>
saier_verify_packaged_dmg() {
  local dmg_path="$1"
  local tmp_dir="$2"
  local do_notarize="${3:-0}"

  local mount_dir="$tmp_dir/verify-dmg-mount"
  rm -rf "$mount_dir"
  mkdir -p "$mount_dir"
  hdiutil attach -nobrowse -readonly -mountpoint "$mount_dir" "$dmg_path" >/dev/null
  local verify_rc=0
  local mounted_app
  mounted_app="$(find "$mount_dir" -maxdepth 2 -name "*.app" -print -quit)"
  if [[ -z "$mounted_app" ]]; then
    echo "Error: no .app bundle found inside mounted $dmg_path" >&2
    verify_rc=1
  else
    codesign --verify --deep --strict --verbose=2 "$mounted_app" || verify_rc=$?
    if [[ "$verify_rc" -eq 0 && "$do_notarize" -eq 1 ]]; then
      xcrun stapler validate -v "$mounted_app" || verify_rc=$?
      spctl --assess --type exec --verbose=2 "$mounted_app" || verify_rc=$?
    fi
  fi
  hdiutil detach "$mount_dir" >/dev/null 2>&1 || hdiutil detach -force "$mount_dir" >/dev/null 2>&1 || true
  rm -rf "$mount_dir"
  if [[ "$verify_rc" -ne 0 ]]; then
    exit "$verify_rc"
  fi
}

# Emits verified signing/notarization status when SAIER_SIGNING_RESULT_OUT is configured (e.g. GITHUB_OUTPUT).
# Args: <is_signed_0_or_1> <is_notarized_0_or_1>
saier_emit_verified_signing_status() {
  local is_signed="${1:-0}"
  local is_notarized="${2:-0}"
  local out_file="${SAIER_SIGNING_RESULT_OUT:-}"
  [[ -z "$out_file" ]] && return 0

  local signed_str="false"
  local notarized_str="false"
  [[ "$is_signed" -eq 1 ]] && signed_str="true"
  [[ "$is_notarized" -eq 1 ]] && notarized_str="true"
  printf 'signed=%s\nnotarized=%s\n' "$signed_str" "$notarized_str" >> "$out_file"
}
