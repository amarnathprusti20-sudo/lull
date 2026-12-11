"""Signs a release file for Lull's updater: ECDSA P-256 over SHA-256, the
signature written beside it as <file>.sig (r and s, 64 bytes, as hex).

The private key comes from the LULL_UPDATE_KEY environment variable (a
GitHub Actions secret): d, x and y as one hex string. Needs `cryptography`.
"""
import os, sys
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature

hexkey = os.environ["LULL_UPDATE_KEY"].strip()
d = int(hexkey[:64], 16)
key = ec.derive_private_key(d, ec.SECP256R1())
path = sys.argv[1]
data = open(path, "rb").read()
r, s = decode_dss_signature(key.sign(data, ec.ECDSA(hashes.SHA256())))
open(path + ".sig", "w").write(r.to_bytes(32, "big").hex() + s.to_bytes(32, "big").hex())
print("signed", path)
