"""Deterministic stdio LSP peer for the pinned plugin workflow, no network."""
import json
import sys


def send(message):
    data = json.dumps(dict(jsonrpc="2.0", **message)).encode()
    sys.stdout.buffer.write(f"Content-Length: {len(data)}\r\n\r\n".encode() + data)
    sys.stdout.buffer.flush()


while True:
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            sys.exit(0)
        if line in (b"\r\n", b"\n"):
            break
        key, value = line.decode().split(":", 1)
        headers[key.lower()] = value.strip()
    request = json.loads(sys.stdin.buffer.read(int(headers["content-length"])))
    method = request.get("method")
    if method == "exit":
        break
    if method == "initialize":
        result = {"capabilities": {"textDocumentSync": 1, "completionProvider": {}}}
    elif method == "textDocument/completion":
        result = [{"label": "nero_completion", "kind": 6, "insertText": "nero_completion"}]
    elif method == "textDocument/didOpen":
        send({"method": "textDocument/publishDiagnostics", "params": {
            "uri": request["params"]["textDocument"]["uri"], "diagnostics": [{
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                "message": "nero diagnostic", "severity": 2}]}})
        continue
    else:
        result = None
    if "id" in request:
        send({"id": request["id"], "result": result})
