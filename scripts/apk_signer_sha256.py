#!/usr/bin/env python3
"""Print the SHA-256 fingerprint of the first v2 signing certificate of an APK.

Pure stdlib so the nightly publish job can verify the signer of the APK it serves
(both freshly built and retained from an earlier same-day run) without installing
the Android SDK. Exits non-zero when no v2 signature is present.
"""
import hashlib
import struct
import sys
import zipfile

MAGIC = b"APK Sig Block 42"
V2_ID = 0x7109871A


def _u64(data, pos):
    return struct.unpack_from("<Q", data, pos)[0], pos + 8


def _u32(data, pos):
    return struct.unpack_from("<I", data, pos)[0], pos + 4


def _lp(data, pos):
    """Read a little-endian 4-byte length-prefixed field."""
    n, pos = _u32(data, pos)
    return data[pos : pos + n], pos + n


def _eocd_pos(data):
    pos = data.rfind(b"PK\x05\x06")
    if pos < 0:
        raise ValueError("no ZIP end-of-central-directory record")
    return pos


def _signing_block(data):
    eocd = _eocd_pos(data)
    cd_offset = struct.unpack_from("<I", data, eocd + 16)[0]
    # apksigner places the magic right before the central directory, preceded by
    # the block size; the ID/value pairs end 8 bytes before that size field.
    # (Equivalent to the layout apksigner emits for minSdk >= 26 v2-only APKs.)
    if cd_offset < 32 or data[cd_offset - 16 : cd_offset] != MAGIC:
        raise ValueError("no APK Signing Block")
    size, _ = _u64(data, cd_offset - 24)
    pairs_start = cd_offset - size
    if pairs_start < 0 or pairs_start + 8 > cd_offset - 24:
        raise ValueError("malformed APK Signing Block size")
    return data[pairs_start : cd_offset - 24]


def _v2_block(data):
    pos = 0
    while pos + 8 <= len(data):
        pair_len, pos = _u64(data, pos)
        if pair_len < 4 or pos + pair_len - 4 > len(data):
            raise ValueError("malformed APK Signing Block pair")
        pair_id = struct.unpack_from("<I", data, pos)[0]
        payload = data[pos + 4 : pos + pair_len]
        pos += pair_len
        if pair_id == V2_ID:
            return payload
    raise ValueError("no APK v2 signature block")


def _first_certificate(v2):
    signers, _ = _lp(v2, 0)
    pos = 0
    while pos + 4 <= len(signers):
        signer, pos = _lp(signers, pos)
        signed_data, _ = _lp(signer, 0)
        # signed data: digests, certificates, additional attributes (all length-prefixed)
        _, p = _lp(signed_data, 0)
        certs, _ = _lp(signed_data, p)
        cert, _ = _lp(certs, 0)
        if cert:
            return cert
    raise ValueError("no signing certificate in v2 block")


def main(path):
    with open(path, "rb") as fh:
        data = fh.read()
    # zipfile validates the archive structure cheaply without extracting it.
    with zipfile.ZipFile(path):
        pass
    cert = _first_certificate(_v2_block(_signing_block(data)))
    print(hashlib.sha256(cert).hexdigest().upper())


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: apk_signer_sha256.py <app.apk>")
    try:
        main(sys.argv[1])
    except (ValueError, OSError, struct.error, zipfile.BadZipFile) as exc:
        sys.exit(f"apk_signer_sha256: {exc}")
