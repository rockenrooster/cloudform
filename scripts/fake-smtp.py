"""Minimal plain SMTP server for tests: accepts every message and appends it to a file.
Usage: python scripts/fake-smtp.py <port> <out-file>"""
import asyncio
import sys

PORT, OUT = int(sys.argv[1]), sys.argv[2]


async def handle(r, w):
    def say(line):
        w.write((line + "\r\n").encode())

    say("220 fake-smtp ready")
    data_mode, buf = False, []
    while line := await r.readline():
        text = line.decode(errors="replace").rstrip("\r\n")
        if data_mode:
            if text == ".":
                with open(OUT, "a", encoding="utf-8") as f:
                    f.write("\n".join(buf) + "\n=====\n")
                data_mode, buf = False, []
                say("250 queued")
            else:
                buf.append(text[1:] if text.startswith("..") else text)
            continue
        cmd = text.split(" ", 1)[0].upper()
        if cmd == "EHLO":
            say("250-fake-smtp")
            say("250 8BITMIME")
        elif cmd == "DATA":
            data_mode = True
            say("354 go ahead")
        elif cmd == "QUIT":
            say("221 bye")
            await w.drain()
            break
        else:
            say("250 ok")
        await w.drain()
    w.close()


async def main():
    server = await asyncio.start_server(handle, "127.0.0.1", PORT)
    async with server:
        await server.serve_forever()


asyncio.run(main())
