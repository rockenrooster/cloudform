"""Authenticator-app codes for test scripts (RFC 6238: SHA-1, 6 digits, 30 s).

    python scripts/totp.py <base32 secret> [last-step-used]   ->   "<step> <code>"

The server refuses a step it has already accepted, so pass the step printed last time to get a
newer one (it waits for the next 30-second window when it has to).
"""
import base64
import hashlib
import hmac
import struct
import sys
import time

secret = sys.argv[1].replace(" ", "").upper()
key = base64.b32decode(secret + "=" * (-len(secret) % 8))
after = int(sys.argv[2]) if len(sys.argv) > 2 else -1
while True:
    now = int(time.time()) // 30
    step = max(now, after + 1)
    if step <= now + 1:  # the server allows one step of clock difference
        break
    time.sleep(1)
digest = hmac.new(key, struct.pack(">Q", step), hashlib.sha1).digest()
offset = digest[-1] & 15
number = (struct.unpack(">I", digest[offset:offset + 4])[0] & 0x7FFFFFFF) % 1_000_000
print(step, f"{number:06d}")
