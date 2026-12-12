"""Signs a release file for Lull's updater: ECDSA P-256 over SHA-256, the
signature written beside it as <file>.sig (r and s, 64 bytes, as hex).

The private key comes from the LULL_UPDATE_KEY environment variable (a
GitHub Actions secret): d, x and y as one hex string. Needs `cryptography`.
"""
import os, sys
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature

# Only the hex digits: a byte-order mark or line break in the secret is
# dropped. Never print the key, not even in an error.
hexkey = "".join(c for c in os.environ.get("LULL_UPDATE_KEY", "") if c in "0123456789abcdefABCDEF")
try:
    if len(hexkey) != 192:
        raise ValueError
    key = ec.derive_private_key(int(hexkey[:64], 16), ec.SECP256R1())
except Exception:
    sys.exit("LULL_UPDATE_KEY isn't a valid key (expected 192 hex digits)")
hexkey = None
path = sys.argv[1]
data = open(path, "rb").read()
r, s = decode_dss_signature(key.sign(data, ec.ECDSA(hashes.SHA256())))
open(path + ".sig", "w").write(r.to_bytes(32, "big").hex() + s.to_bytes(32, "big").hex())
print("signed", path)
