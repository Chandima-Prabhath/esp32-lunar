#!/usr/bin/env python3
import pathlib
import socketserver
import ssl
import sys
import threading

cert_path, key_path, ready_path = sys.argv[1:4]
PAYLOAD_BYTES = 256 * 1024

context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.minimum_version = ssl.TLSVersion.TLSv1_3
context.maximum_version = ssl.TLSVersion.TLSv1_3
context.load_cert_chain(certfile=cert_path, keyfile=key_path)

class ThreadedServer(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        tls = None
        try:
            tls = context.wrap_socket(self.request, server_side=True)
            tls.settimeout(20)
            request = bytearray()
            while b"\r\n\r\n" not in request:
                part = tls.recv(4096)
                if not part:
                    return
                request.extend(part)
                if len(request) > 8192:
                    return

            if self.server.server_address[1] == self.server.github_port:
                location = (
                    f"https://release-assets.githubusercontent.com:{self.server.asset_port}"
                    "/firmware.bin?token=" + ("a" * 3072)
                )
                response = (
                    "HTTP/1.1 302 Found\r\n"
                    f"Location: {location}\r\n"
                    "Content-Length: 0\r\n"
                    "Connection: close\r\n\r\n"
                ).encode("ascii")
                tls.sendall(response)
            else:
                payload = bytes((index * 31 + 7) % 251 for index in range(PAYLOAD_BYTES))
                headers = (
                    "HTTP/1.1 200 OK\r\n"
                    f"Content-Length: {len(payload)}\r\n"
                    "Content-Type: application/octet-stream\r\n"
                    "Server: Windows-Azure-Blob/1.0 Microsoft-HTTPAPI/2.0\r\n"
                    "x-ms-request-id: " + ("r" * 64) + "\r\n"
                    "x-ms-version: 2018-11-09\r\n"
                    "x-ms-creation-time: Wed, 12 Feb 2025 00:00:00 GMT\r\n"
                    "x-ms-blob-type: BlockBlob\r\n"
                    "x-ms-lease-status: unlocked\r\n"
                    "x-ms-lease-state: available\r\n"
                    "x-ms-server-encrypted: true\r\n"
                    "x-ms-meta-build-id: " + ("b" * 64) + "\r\n"
                    "x-ms-meta-release-channel: " + ("d" * 64) + "\r\n"
                    "ETag: \"" + ("e" * 64) + "\"\r\n"
                    "Content-MD5: " + ("m" * 24) + "\r\n"
                    "Last-Modified: Wed, 12 Feb 2025 00:00:00 GMT\r\n"
                    "Accept-Ranges: bytes\r\n"
                    "Content-Disposition: attachment; filename=firmware.bin\r\n"
                    "Connection: close\r\n\r\n"
                ).encode("ascii")
                tls.sendall(headers)
                # Force one full-size TLS 1.3 application-data record. The
                # embedded client must buffer 16 KiB plaintext plus TLS overhead.
                max_record_payload = 16 * 1024
                tls.sendall(payload[:max_record_payload])
                for offset in range(max_record_payload, len(payload), 997):
                    tls.sendall(payload[offset:offset + 997])

            try:
                while tls.recv(4096):
                    pass
            except (OSError, ssl.SSLError, TimeoutError):
                pass
        except (OSError, ssl.SSLError, TimeoutError):
            pass
        finally:
            if tls is not None:
                try:
                    tls.close()
                except OSError:
                    pass

github_server = ThreadedServer(("127.0.0.1", 0), Handler)
asset_server = ThreadedServer(("127.0.0.1", 0), Handler)
github_server.github_port = github_server.server_address[1]
github_server.asset_port = asset_server.server_address[1]
asset_server.github_port = github_server.server_address[1]
asset_server.asset_port = asset_server.server_address[1]

threading.Thread(target=github_server.serve_forever, daemon=True).start()
threading.Thread(target=asset_server.serve_forever, daemon=True).start()
pathlib.Path(ready_path).write_text(
    f"{github_server.github_port} {asset_server.asset_port}\n",
    encoding="ascii",
)
threading.Event().wait()
