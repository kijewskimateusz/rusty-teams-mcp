"""Exercise the optional read client's HTTP transport with synthetic data."""
from http.server import BaseHTTPRequestHandler, HTTPServer
from importlib import import_module
import json
from threading import Thread
import unittest

reads = import_module("check-teams-mcp-reads")


class ReadClientTests(unittest.TestCase):
    def test_authenticated_session_and_streamed_reply(self):
        requests = []

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_POST(self):
                request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                requests.append((self.path, self.headers["Authorization"], self.headers.get("Mcp-Session-Id")))
                self.send_response(202 if "id" not in request else 200)
                if request["method"] == "initialize":
                    self.send_header("Mcp-Session-Id", "test-session")
                    self.send_header("Content-Type", "application/json")
                    self.end_headers()
                    self.wfile.write(b'{"id":1,"result":{}}')
                elif "id" in request:
                    self.send_header("Content-Type", "text/event-stream")
                    self.end_headers()
                    self.wfile.write(b': keepalive\n\ndata: {"id":2,"result":{"structuredContent":{"state":"ready"}}}\n\n')
                else:
                    self.end_headers()

        with HTTPServer(("127.0.0.1", 0), Handler) as server:
            thread = Thread(target=server.serve_forever)
            thread.start()
            try:
                client = reads.Client(server.server_port, "synthetic")
                client.rpc("initialize", {})
                client.rpc("notifications/initialized", {}, notify=True)
                self.assertEqual(client.call("session_status"), {"state": "ready"})
            finally:
                server.shutdown()
                thread.join()
        self.assertEqual(requests, [("/mcp", "Bearer synthetic", session)
                                    for session in [None, "test-session", "test-session"]])
