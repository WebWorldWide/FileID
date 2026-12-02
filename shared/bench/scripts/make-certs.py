#!/usr/bin/env python3
"""Writes ca.pem (trusted by the clients), cert.pem and key.pem (the server's end-entity certificate) into DIR.

usage: make-certs.py DIR
"""
import subprocess, sys
from pathlib import Path

directory = Path(sys.argv[1])
directory.mkdir(parents=True, exist_ok=True)


def openssl(*args):
    subprocess.run(["openssl", *args], cwd=directory, check=True, stderr=subprocess.DEVNULL)


key_args = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"]
openssl("req", "-x509", *key_args, "-keyout", "ca.key", "-out", "ca.pem", "-days", "30", "-subj", "/CN=bench-ca",
        "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign")
openssl("req", *key_args, "-keyout", "key.pem", "-out", "leaf.csr", "-subj", "/CN=localhost")
(directory / "leaf.ext").write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\n"
                                    "extendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n")
openssl("x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-out", "cert.pem",
        "-days", "30", "-extfile", "leaf.ext")
