#!/bin/bash
# Local maintainer signing. Run on a trusted Unix host. No system trust changes.
set -euo pipefail
umask 077
repo=$(cd "$(dirname "$0")/.." && pwd -P)
cert="$repo/distribution/authenticode.pem"
ssl=${OPENSSL:-openssl}
signer=${OSSLSIGNCODE:-osslsigncode}
fail() { printf '%s\n' "$1" >&2; exit 1; }
fingerprint() { "$ssl" x509 -in "$cert" -outform DER | "$ssl" dgst -sha256 -r | cut -d' ' -f1; }
verify() {
    "$signer" verify -CAfile "$cert" -TSA-CAfile "${QUILLTRACE_TSA_CA:-/etc/ssl/cert.pem}" \
        -require-leaf-hash "sha256:$(fingerprint)" -in "$1"
}
if [[ ${1:-} == verify && $# == 2 ]]; then verify "$2"; exit; fi
keypath=${QUILLTRACE_AUTHENTICODE_DIR:?set an absolute, private signing directory}
[[ "$keypath" == /* && ! -L "$keypath" ]] || fail "Absolute private path required"
parent=$(cd "$(dirname "$keypath")" && pwd -P)
base=$(basename "$keypath")
[[ "$base" != . && "$base" != .. && "$base" != / ]] || fail "Invalid signing path"
dir="$parent/$base"
case "$dir/" in "$repo/"*) fail "Keep the private key outside the checkout";; esac
key="$dir/windows-signing.key"
case "${1:-}" in
init)
    [[ $# == 1 && ! -e "$cert" && ! -L "$cert" ]] || fail "A public certificate already exists"
    mkdir -m 700 "$dir"
    "$ssl" req -x509 -newkey rsa:3072 -nodes -keyout "$key" -out "$dir/public.pem" \
        -sha256 -days 1095 -subj '/CN=QuillTrace (self-signed)' \
        -addext 'basicConstraints=critical,CA:FALSE' -addext 'keyUsage=critical,digitalSignature' \
        -addext 'extendedKeyUsage=codeSigning' -addext 'subjectKeyIdentifier=hash'
    (set -C; cat "$dir/public.pem" > "$cert")
    "$ssl" x509 -in "$cert" -noout -subject -dates -fingerprint -sha256
    ;;
sign)
    [[ $# == 3 || ( $# == 4 && "$4" == --offline ) ]] || fail "sign INPUT.exe OUTPUT.exe [--offline]"
    [[ -f "$2" && ! -L "$2" && ! -e "$3" && ! -L "$3" ]] || fail "Use a plain input file and a new output file"
    [[ -d "$dir" && -O "$dir" && ! -L "$dir" && -O "$key" && -f "$key" && ! -L "$key" ]] || fail "Invalid signing key location"
    if [[ "$(uname -s)" == Darwin ]]; then
        modes=$(stat -f '%Lp' "$dir" "$key")
    else
        modes=$(stat -c '%a' "$dir" "$key")
    fi
    [[ "$modes" == $'700\n600' ]] || fail "Expected directory mode 700 and key mode 600"
    "$ssl" x509 -in "$cert" -noout -checkend 0
    tmp=$(mktemp -d "$(dirname "$3")/.qt-sign.XXXXXXXX")
    trap 'rm -f "$tmp/signed.exe"; rmdir "$tmp"' EXIT
    args=()
    if [[ $# == 3 ]]; then args+=(-ts "${QUILLTRACE_TIMESTAMP_URL:-http://timestamp.digicert.com}"); fi
    "$signer" sign -certs "$cert" -key "$key" -h sha256 -n QuillTrace \
        -i https://github.com/zw8388527-ml/QuillTrace \
        ${args[@]+"${args[@]}"} -in "$2" -out "$tmp/signed.exe"
    verify "$tmp/signed.exe"
    ln "$tmp/signed.exe" "$3"
    ;;
*) fail "Usage: bash scripts/authenticode.sh init | sign INPUT.exe OUTPUT.exe [--offline] | verify SIGNED.exe";;
esac
