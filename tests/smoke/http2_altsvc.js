const http2 = require("node:http2");
const server = http2.createServer();
server.on("session", (s) => {
  s.altsvc('h2=":8000"', "https://a.example");
  s.altsvc('h2=":9001"; ma=60', new URL("https://b.example:8443/path"));
  for (const bad of [[1, "https://a.example"], ['h2=":1"', 0], ['h2=":1"', "not a url"], ['h2=":1"', 2 ** 32], ['h2="\u00e9"', "https://a.example"]]) {
    try { s.altsvc(...bad); console.log("no error"); } catch (e) { console.log("altsvc", e.code); }
  }
  s.origin("https://a.example");
});
server.on("stream", (stream) => {
  stream.session.altsvc('h2="alt:1"', stream.id);
  stream.respond({ ":status": 200 });
  stream.end("ok");
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect("http://127.0.0.1:" + server.address().port);
  const seen = [];
  client.on("altsvc", (alt, origin, streamId) => seen.push([alt, origin, streamId]));
  client.on("origin", () => seen.push("origin"));
  const req = client.request({ ":path": "/" });
  req.resume();
  req.on("close", () => setTimeout(() => {
    for (const s of seen) console.log(JSON.stringify(s));
    console.log("originSet", client.originSet);
    client.close();
    server.close();
  }, 50));
});
