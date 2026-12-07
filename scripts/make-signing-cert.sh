#!/usr/bin/env bash
# Creates a self-signed code-signing certificate in your login keychain, so
# scripts/package.sh signs every build with the same identity.
#
#   scripts/make-signing-cert.sh
#
# A fallback for Macs without an Apple Development certificate, which
# scripts/package.sh prefers. It gives every build the same designated
# requirement, but it has no Team ID, and the Keychain keys "Always Allow" for
# the vault key on the Team ID, so new builds still prompt for the key. Get a
# free Apple Development certificate (Xcode ▸ Settings ▸ Accounts ▸ Manage
# Certificates) to stop that. The certificate never leaves this Mac and is not
# for distribution. Running the script again does nothing once the identity
# exists. To remove it, delete "Tally Local Code Signing" in Keychain Access.
set -euo pipefail

name="Tally Local Code Signing"
keychain="$HOME/Library/Keychains/login.keychain-db"

if security find-certificate -c "$name" "$keychain" >/dev/null 2>&1; then
    echo "\"$name\" already exists"
    exit 0
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The system LibreSSL writes a PKCS#12 file `security import` accepts.
/usr/bin/openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
    -subj "/CN=$name" \
    -keyout "$work/key.pem" -out "$work/cert.pem" \
    -config <(printf '%s\n' '[req]' 'distinguished_name=dn' 'x509_extensions=ext' '[dn]' \
        '[ext]' 'basicConstraints=critical,CA:false' 'keyUsage=critical,digitalSignature' \
        'extendedKeyUsage=critical,codeSigning') 2>/dev/null
password=$(/usr/bin/openssl rand -hex 16)
/usr/bin/openssl pkcs12 -export -inkey "$work/key.pem" -in "$work/cert.pem" \
    -name "$name" -out "$work/identity.p12" -passout "pass:$password"
# -T lets codesign use the key without asking each time.
security import "$work/identity.p12" -k "$keychain" -P "$password" -T /usr/bin/codesign >/dev/null
echo "created \"$name\" in the login keychain"
