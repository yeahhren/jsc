"use strict";
const url = require("node:url");

function show(label, f) {
  let r;
  try {
    r = f();
  } catch (e) {
    r = "throws " + e.name + " " + (e.code || "") + " " + e.message;
  }
  console.log(label, typeof r === "string" ? JSON.stringify(r) : String(r));
}
const parts = (u) => [u.href, u.origin, u.protocol, u.username, u.password, u.host, u.hostname, u.port, u.pathname, u.search, u.hash].join(" | ");

const inputs = [
  "https://example.com",
  "https://example.com/",
  "HTTPS://EXAMPLE.COM:443/a/./b/../c?x=1#f",
  "https://user:pw@example.com:8080/a/b/c?x=1&y=2#frag",
  "http://example.com:80/",
  "http://[::1]:3000/p",
  "http://[2001:db8:0:0:0:0:2:1]/",
  "http://192.168.0.1/",
  "http://0x7f.1/",
  "http://3232235521/",
  "http://1.2.3/",
  "http://256.256.256.256/",
  "  https://trim.example/\t\n ",
  "https://ex\tam\nple.com/pa\tth",
  "https://example.com/a b/%7e?q=a b#h a",
  "https://example.com/ü?ü=ü#ü",
  "https://münchen.de/",
  "https://xn--mnchen-3ya.de/",
  "https://xn--a.com/",
  "https://EXAMPLE.com./",
  "https://a..b/",
  "https://ex%41mple.com/",
  "https://%zz.com/",
  "file:///C:/Users/x.txt",
  "file://host/share/x",
  "file:/etc/passwd",
  "FILE:///etc/../etc/hosts",
  "mailto:someone@example.com",
  "data:text/plain,hello world",
  "javascript:alert(1)",
  "blob:https://example.com/uuid",
  "blob:ftp://x/y",
  "about:blank",
  "ws://example.com/chat",
  "wss://example.com:443/",
  "ftp://ftp.example.com:21/x",
  "foo://bar/baz?q#h",
  "foo:/bar",
  "foo:bar",
  "sc://ñ.com/",
  "http://example.com/?",
  "http://example.com/#",
  "http://example.com?a=1",
  "http://example.com\\a\\b",
  "http://user@/",
  "http://:80/",
  "http://exa mple.com/",
  "http://example.com:99999/",
  "http://example.com:0080/",
  "https://example.com:/",
  "",
  "noscheme",
  "//no-scheme.example/",
  "http://a/b/c/d;p?q",
  "non-special://test:@test/x",
  "http://example.com/%2e%2E/x",
  "http://example.com/a/%2e/b",
  "http://ex.com/\u{1F600}",
  "http://ex.com/?q=\u{1F600}&r=\uD800",
  "https://example.org/?a=%zz",
];
for (const s of inputs) show("parse " + JSON.stringify(s), () => parts(new URL(s)));

const rel = ["g", "./g", "g/", "/g", "//g", "?y", "g?y", "#s", "g#s", "..", "../g", "../..", "../../../g", "", ".", "g;x", "http:g", "https://other/x", " g ", "\\g"];
for (const r of rel) show("rel " + JSON.stringify(r), () => new URL(r, "http://a/b/c/d;p?q").href);
show("rel base invalid", () => new URL("g", "nope"));
for (const h of ["xn--a.com", "XN--A.com", "xn--.com", "xn--a.xn--b", "a.xn--a.com:8080", "xn--münchen.de", "u:p@xn--zz.org", "xn--ls8h.la"]) {
  show("xn " + JSON.stringify(h), () => parts(new URL("https://" + h + "/p?q#f")));
  show("xn rel " + JSON.stringify(h), () => parts(new URL("../x?y", "https://" + h + "/a/b")));
  show("xn can " + JSON.stringify(h), () => URL.canParse("https://" + h + "/"));
}
show("xn set host", () => { const u = new URL("https://a.com/p"); u.host = "XN--A.com:81"; return parts(u); });
show("xn set hostname", () => { const u = new URL("https://a.com:9/p"); u.hostname = "xn--b.net"; return parts(u); });
show("xn set path keeps", () => { const u = new URL("https://xn--a.com/p"); u.pathname = "/q"; u.searchParams.append("k", "v"); return parts(u); });
show("xn set bad", () => { const u = new URL("https://a.com/p"); u.hostname = "xn--münchen.de"; return u.href; });
show("xn domain", () => ["xn--a.com", "XN--A.com", "xn--ls8h.xn--a", "xn--münchen.de", "ex ample", "xn--zz"].map((d) => url.domainToUnicode(d) + "/" + url.domainToASCII(d)).join(" "));
show("xn file",() => url.fileURLToPath("file://xn--a.com/share/x", { windows: true }));
show("rel base URL obj", () => new URL("x", new URL("https://a.com/b/")).href);
show("rel opaque base", () => new URL("x", "mailto:a@b"));
show("err props", () => { try { new URL("nope", "bad"); } catch (e) { return e.code + " " + e.input + " " + e.base; } });
show("canParse", () => [URL.canParse("https://a"), URL.canParse("nope"), URL.canParse("x", "https://a/"), URL.canParse("x", "bad"), URL.canParse()].join(","));
show("parse static", () => String(URL.parse("nope")) + " " + URL.parse("/x", "https://a.com").href);
show("toString/json", () => { const u = new URL("https://a.com/p?q#h"); return u.toString() + " " + JSON.stringify({ u }); });
show("identity", () => { const s = "https://example.com/path?x=1"; return new URL(s).href === s; });

const setters = [
  ["protocol", ["http", "https:", "ftp", "foo", "file", "", "ht tp", "HTTPS"]],
  ["username", ["bob", "b@b", "", "ü"]],
  ["password", ["secret", "p:w", ""]],
  ["host", ["other.com", "other.com:81", "other.com:443", "", "[::2]", "a b", "x:abc"]],
  ["hostname", ["other.com", "", "OTHER.COM", "münchen.de", "a:1"]],
  ["port", ["81", "443", "", "99999", "12ab", "-1", "0", " 8"]],
  ["pathname", ["/x/y", "x", "", "/a b", "/%2e/", "/ü"]],
  ["search", ["?a=1", "a=2", "", "?", "#x", "a b"]],
  ["hash", ["#x", "y", "", "#", "a b"]],
  ["href", ["https://new.com/", "nope"]],
];
for (const [k, vals] of setters) {
  for (const v of vals) {
    for (const base of ["https://user:pw@example.com:8080/a/b?x=1#f", "file:///C:/x", "mailto:a@b.c"]) {
      show("set " + k + " " + JSON.stringify(v) + " on " + base, () => { const u = new URL(base); u[k] = v; return parts(u); });
    }
  }
}

const spInputs = ["", "?", "a=1", "?a=1&b=2", "a=1&a=2&b", "&&a=&=b&", "a+b=c+d", "a%20b=%41%zz%", "é=ü", "%C3%A9=%E2%9C%93", "a=%F0%9F%98%80", "a=%FF", "=", "a=b=c"];
for (const s of spInputs) show("sp parse " + JSON.stringify(s), () => { const p = new URLSearchParams(s); return JSON.stringify([...p]) + " " + p.toString() + " " + p.size; });
show("sp record", () => new URLSearchParams({ a: "1", b: 2, "c d": "e&f" }).toString());
show("sp pairs", () => new URLSearchParams([["a", "1"], ["b", "2"], ["a", "3"]]).toString());
show("sp bad pair", () => new URLSearchParams([["a"]]));
show("sp iterable", () => new URLSearchParams(new Map([["x", "y"]])).toString());
show("sp lone surrogate", () => new URLSearchParams([["\uD800", "\uDC00x"]]).toString());
show("sp encode set", () => new URLSearchParams({ k: " !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~é\u{1F600}" }).toString());
show("sp methods", () => {
  const p = new URLSearchParams("a=1&b=2&a=3&c=4");
  const out = [p.get("a"), p.get("z"), p.getAll("a").join("+"), p.has("b"), p.has("a", "3"), p.has("a", "9")];
  p.set("a", "X");
  out.push(p.toString());
  p.delete("b");
  out.push(p.toString());
  p.append("b", "5");
  p.delete("a", "nope");
  out.push(p.toString());
  p.delete("a", "X");
  out.push(p.toString());
  return out.join(" ");
});
show("sp sort", () => { const p = new URLSearchParams("z=1&a=2&é=3&a=1&B=4&\u{1F600}=5&\uFFFD=6"); p.sort(); return p.toString(); });
show("sp foreach", () => { const p = new URLSearchParams("a=1&b=2"); const r = []; p.forEach((v, k, o) => r.push(k + v + (o === p))); return r.join(","); });
show("sp iter live", () => { const p = new URLSearchParams("a=1&b=2&c=3"); const r = []; for (const [k] of p) { r.push(k); if (k === "a") p.delete("b"); } return r.join(","); });
show("sp keys/values", () => { const p = new URLSearchParams("a=1&b=2"); return [...p.keys()].join() + [...p.values()].join(); });
show("sp inspect", () => require("node:util").inspect(new URLSearchParams("a=1&b=x y")));

show("url sp identity", () => { const u = new URL("https://a.com/?x=1"); return u.searchParams === u.searchParams; });
show("url sp append", () => { const u = new URL("https://a.com/p?x=1#h"); u.searchParams.append("y", "a b"); return parts(u); });
show("url sp delete all", () => { const u = new URL("https://a.com/p?x=1#h"); u.searchParams.delete("x"); return parts(u); });
show("url sp many", () => { const u = new URL("https://a.com/p#h"); const sp = u.searchParams; for (let i = 0; i < 50; i++) sp.append("k" + i, "v" + i); for (let i = 0; i < 50; i += 2) sp.delete("k" + i); sp.set("k1", "z"); sp.sort(); return u.href; });
show("url sp then search set", () => { const u = new URL("https://a.com/?x=1"); const sp = u.searchParams; sp.append("y", "2"); u.search = "?z=3"; return u.href + " " + sp.toString() + " " + sp.get("z"); });
show("url sp then href set", () => { const u = new URL("https://a.com/?x=1"); const sp = u.searchParams; sp.append("y", "2"); u.href = "https://b.com/?q=9"; sp.append("w", "1"); return u.href + " " + sp.toString(); });
show("url sp hash then", () => { const u = new URL("https://a.com/?x=1"); u.searchParams.append("y", "2"); u.hash = "h"; return u.href; });
show("url sp pathname then", () => { const u = new URL("https://a.com/?x=1"); u.searchParams.set("x", "2"); u.pathname = "/p"; return u.href; });
show("url sp encoding", () => { const u = new URL("https://a.com/?a=%20b&c=d+e"); return u.searchParams.get("a") + "|" + u.searchParams.get("c") + "|" + (u.searchParams.append("f", "g h"), u.search); });
show("url sp sort", () => { const u = new URL("https://a.com/?b=2&a=1"); u.searchParams.sort(); return u.href; });
show("url json after sp", () => { const u = new URL("https://a.com/"); u.searchParams.append("a", "1"); return JSON.stringify(u) + String(u); });
show("url inspect", () => require("node:util").inspect(new URL("https://u:p@a.com:81/p?q=1#h")));

show("fileURLToPath", () => url.fileURLToPath("file:///C:/a%20b/c.txt", { windows: true }));
show("fileURLToPath posix", () => url.fileURLToPath("file:///a%20b/c.txt", { windows: false }));
show("pathToFileURL posix", () => url.pathToFileURL("/a b/c#?.txt", { windows: false }).href);
show("domainToASCII", () => url.domainToASCII("münchen.de") + " " + url.domainToASCII("xn--iñvalid.com") + "|");
show("domainToUnicode", () => url.domainToUnicode("xn--mnchen-3ya.de"));
show("punycode bad", () => new URL("https://xn--ls8h.la/").hostname);
show("legacy parse", () => JSON.stringify(url.parse("http://u:p@h.com:8/p?q=1#x")));
show("legacy format", () => url.format({ protocol: "https", hostname: "a.com", pathname: "/x", query: { a: 1 } }));
show("legacy resolve", () => url.resolve("http://a/b/c", "../d"));

show("new URL()", () => new URL());
show("URL.parse()", () => URL.parse());
show("sp append 1 arg", () => new URLSearchParams().append("a"));
show("sp get 0 args", () => new URLSearchParams().get());
show("sp has 0 args", () => new URLSearchParams().has());
show("sp set 1 arg", () => new URLSearchParams().set("a"));
show("sp delete 0 args", () => new URLSearchParams().delete());
show("sp getAll 0 args", () => new URLSearchParams().getAll());
show("sp keys bad this", () => URLSearchParams.prototype.keys.call({}));
show("sp get bad this", () => URLSearchParams.prototype.get.call({}, "a"));
show("sp size bad this", () => Object.getOwnPropertyDescriptor(URLSearchParams.prototype, "size").get.call({}));
show("sp method lengths", () => ["append", "delete", "get", "getAll", "has", "set", "sort", "forEach", "keys", "toString"].map((k) => URLSearchParams.prototype[k].length).join(","));
show("sp iter tag", () => Object.prototype.toString.call(new URLSearchParams("a=1").keys()));
show("sp iter proto", () => { const it = new URLSearchParams("a=1").keys(); const p = Object.getPrototypeOf(it); return Object.getOwnPropertyNames(p).join(",") + " " + (Object.getPrototypeOf(p) === Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()))) + " " + JSON.stringify(Object.getOwnPropertyDescriptor(p, "next")) + " " + JSON.stringify(Object.getOwnPropertyDescriptor(p, Symbol.toStringTag)); });
show("sp iter bad this", () => Object.getPrototypeOf(new URLSearchParams().keys()).next.call({}));
show("sp iter after search set", () => { const u = new URL("http://x/?a=1"); const e = u.searchParams.entries(); u.search = "?z=9&y=8"; return [...e].join("|"); });
show("sp iter append", () => { const s = new URLSearchParams("x=1"); const k = s.keys(); s.append("y", "2"); return [...k].join(","); });
show("sp iter not sticky", () => { const s = new URLSearchParams(""); const k = s.values(); const a = k.next().done; s.append("q", "v"); return a + " " + JSON.stringify(k.next()); });
show("sp iter inspect", () => { const util = require("node:util"); const s = new URLSearchParams("a=1&b=2&c=3"); const it = s.entries(); const a = util.inspect(it); it.next(); return a + " / " + util.inspect(it) + " / " + util.inspect(s.keys()) + " / " + util.inspect(s.values()) + " / " + util.inspect(new URLSearchParams().keys()); });
show("sp forOf delete", () => { const s = new URLSearchParams("a=1&b=2&c=3"); const out = []; for (const [k, v] of s) { if (k === "a") s.delete("b"); out.push(k + v); } return out.join(","); });
show("url sp delete all", () => { const u = new URL("http://x/p?q=1#h"); u.searchParams.append("r", "a b"); u.searchParams.delete("q"); const a = u.href + " " + u.search + " " + u.hash; u.searchParams.delete("r"); return a + " " + u.href + " " + JSON.stringify(u.search); });
show("url sp sort empty", () => { const u = new URL("http://x/p?#h"); const a = u.href + JSON.stringify(u.search); u.searchParams.sort(); return a + " " + u.href; });
show("url sp sort reencode", () => { const u = new URL("http://x/p?a=%20b"); u.searchParams.sort(); return u.href; });
show("url sp lazy then setter", () => { const u = new URL("http://x/p?a=1#f"); u.searchParams.append("b", "2"); u.hash = "g"; u.searchParams.set("a", "3"); u.pathname = "/q"; return u.href + " " + u.search + " " + u.searchParams; });
show("url sp lazy then search", () => { const u = new URL("http://x/?a=1"); const s = u.searchParams; s.append("b", "2"); u.search = "c=3"; return u.href + " " + s + " " + s.size; });
show("url sp lazy then href", () => { const u = new URL("http://x/?a=1"); const s = u.searchParams; s.append("b", "2"); u.href = "http://y/?d=4"; s.append("e", "5"); return u.href + " " + s; });
show("url sp many", () => { const u = new URL("https://user:pw@example.com:8080/a/b/c?x=1&y=2#frag"); const sp = u.searchParams; for (let j = 0; j < 20; j++) sp.append("k" + j, "v"); sp.delete("k3"); sp.set("k5", "z"); return u.href; });
show("url sp origin unaffected", () => { const u = new URL("https://a.com:8/p?x"); u.searchParams.append("y", "1"); return [u.origin, u.host, u.pathname, u.hash, JSON.stringify(u.toJSON())].join(" "); });

const parseCases = [
  ["http://a/^`{}|[]\\x"],
  ["foo://a/^`{}|[]\\x"],
  ["mailto:a b ?x"],
  ["mailto:a b #x"],
  ["mailto:a b "],
  ["mailto:a b"],
  ["mailto:a  b  c   "],
  ["sc:a b?x y"],
  ["http://xn--a.com/"],
  ["http://xn--/"],
  ["http://xn--a-/"],
  ["http://XN--ZCA.com/"],
  ["http://xn--zca.com/"],
  ["http://a.xn--zca.com/"],
  ["http://xn--zca.ü/"],
  ["http://ü.com/"],
  ["http://xn--ls8h.la/"],
  ["http://xn--a.xn--b/"],
  ["http://xn--abc-/"],
  ["http://-a-.com/"],
  ["http://a..b/"],
  ["http://%41.com/"],
  ["http://%zz.com/"],
  ["http://%25/"],
  ["http://a%2Eb/"],
  ["http://1.2.3/"],
  ["http://0x7f.1/"],
  ["http://0x/"],
  ["http://1.2.3.4.5/"],
  ["http://1.2.3.0x/"],
  ["http://foo.1/"],
  ["http://foo.09/"],
  ["http://256.256.256.256/"],
  ["http://4294967295/"],
  ["http://4294967296/"],
  ["http://1.2.3.4./"],
  ["http://1..2/"],
  ["http://[::1]/"],
  ["http://[1:0:0:0:0:0:0:1]/"],
  ["http://[::ffff:1.2.3.4]/"],
  ["http://[0:0::0:0:8]/"],
  ["http://[1::2::3]/"],
  ["http://a:b@c@d/"],
  ["http://@h/"],
  ["http://:@h/"],
  ["http://u@/"],
  ["http://h:0080/"],
  ["http://h:80/"],
  ["http://h:65536/"],
  ["http://h:/"],
  ["http://h:8a/"],
  ["file:///C|/x"],
  ["file://C:/x"],
  ["file:/C:/../.."],
  ["file://localhost/x"],
  ["file://LOCALHOST/x"],
  ["..", "file:///C:/a/b"],
  ["/x", "file:///C:/a/b"],
  ["//h/x", "file:///C:/a/b"],
  ["D:", "file:///C:/a/b"],
  ["?q", "file:///C:/a/b?z#f"],
  ["#f2", "file:///C:/a/b?z#f"],
  ["", "file:///C:/a/b?z#f"],
  ["x", "web+x:/.//a/b"],
  ["web+x://h/../..//x"],
  ["web+x:/..//x"],
  ["web+x:/a/..//x"],
  ["#x", "mailto:a"],
  ["x", "mailto:a"],
  ["http:x", "http://h/a/b"],
  ["https:x", "http://h/a/b"],
  ["http:\\\\h\\a", undefined],
  ["  http://h/ \t\n "],
  ["http://h/a\tb\nc"],
  ["http://h/%2e/%2E%2e/x/.%2E"],
  ["http://h/\ud800x"],
  ["http://h/?a'b\"c"],
  ["foo://h/?a'b"],
  ["http://h/#a b`c<"],
  ["non-spec:/.//p"],
  ["non-spec:/..//p"],
  ["sc://ñ/"],
  ["sc://h%20/"],
  ["sc://h x/"],
  ["sc:// /"],
  ["sc:///x"],
  ["sc://@/x"],
  ["sc://u:p@/x"],
  ["http://h\u00ad/"],
  ["http://\u00ad/"],
  ["http://a.b./"],
  ["http://A.B/"],
  ["http://h/a?b#c?d#e"],
  ["javascript:alert(1)"],
  ["data:text/plain,a b"],
  ["blob:https://a.com/x"],
  ["http://[::1]:80/"],
  ["ws://h:80/"],
  ["wss://h:443/"],
  ["ftp://h:21/"],
  ["HTTP://H/"],
  ["h", "http://h/"],
  ["", ""],
  ["a:", undefined],
  ["a:/", undefined],
  ["a://", undefined],
  ["http://h/\u0000"],
  ["http://h:65535/"],
  ["http://h:00000000000000000000080/"],
];
for (const [s, b] of parseCases) show("wp " + JSON.stringify([s, b]), () => parts(b === undefined ? new URL(s) : new URL(s, b)));
const setCases = [
  ["http://a.com:8/p", "host", "h:x"],
  ["http://a.com:8/p", "host", "h:99x"],
  ["http://a.com:8/p", "host", "h:"],
  ["http://a.com:8/p", "host", ":9"],
  ["http://a.com:8/p", "host", "h/x?y#z"],
  ["http://a.com:8/p", "host", "h\\x"],
  ["http://a.com:8/p", "host", "[::1]:7"],
  ["http://a.com:8/p", "host", "h:80"],
  ["http://a.com:8/p", "host", "\th\n"],
  ["http://a.com:8/p", "host", " h"],
  ["http://a.com:8/p", "hostname", "h:9"],
  ["http://a.com:8/p", "hostname", "h/x"],
  ["http://a.com:8/p", "hostname", "[::1]"],
  ["foo://a.com:8/p", "host", ""],
  ["foo://u@a.com/p", "host", ""],
  ["foo://a.com/p", "host", ""],
  ["foo://a.com/p", "hostname", ""],
  ["foo:/p", "host", "h"],
  ["foo:p", "host", "h"],
  ["foo://a/p", "host", "h x"],
  ["foo://a/p", "host", "ü"],
  ["file:///p", "host", "h"],
  ["file://h/p", "host", ""],
  ["file://h/p", "host", "localhost"],
  ["file://h/p", "host", "h:8"],
  ["file://h/p", "host", "C:"],
  ["file://h/p", "hostname", "x"],
  ["http://a/p", "port", "8080abc"],
  ["http://a/p", "port", "abc"],
  ["http://a:9/p", "port", ""],
  ["http://a:9/p", "port", "65536"],
  ["http://a:9/p", "port", "080"],
  ["http://a:9/p", "port", "80"],
  ["http://a:9/p", "port", "\t81"],
  ["http://a:9/p", "port", "8\t2"],
  ["file:///p", "port", "8"],
  ["foo:p", "port", "8"],
  ["foo:///p", "port", "8"],
  ["foo://h/p", "port", "8"],
  ["http://a/p", "protocol", "https:x"],
  ["http://a/p", "protocol", "foo"],
  ["foo://a/p", "protocol", "http"],
  ["http://u@a/p", "protocol", "file"],
  ["http://a:9/p", "protocol", "file"],
  ["http://a/p", "protocol", "file"],
  ["file:///p", "protocol", "http"],
  ["file://h/p", "protocol", "http"],
  ["http://a:443/p", "protocol", "https"],
  ["http://a:443/p", "protocol", "ws"],
  ["https://a:80/p", "protocol", "http"],
  ["http://a/p", "protocol", "1http"],
  ["http://a/p", "protocol", "ht\ttp"],
  ["http://a/p", "protocol", "h:ttp"],
  ["foo://a/p", "protocol", "bar"],
  ["foo:p", "protocol", "bar"],
  ["http://a/p", "username", "a:b@c"],
  ["http://a/p", "password", "a:b@c"],
  ["http://u:p@a/p", "username", ""],
  ["http://u:p@a/p", "password", ""],
  ["http://:p@a/p", "password", ""],
  ["file:///p", "username", "x"],
  ["foo:p", "username", "x"],
  ["foo:///p", "username", "x"],
  ["foo://h/p", "username", "x"],
  ["http://a/p", "pathname", "a?b#c"],
  ["http://a/p", "pathname", "\\x\\y"],
  ["foo://a/p", "pathname", "\\x\\y"],
  ["foo://a/p", "pathname", "x"],
  ["foo:/p", "pathname", "//x"],
  ["foo:/p", "pathname", ""],
  ["foo://a/p", "pathname", ""],
  ["foo:p", "pathname", "x"],
  ["file:///p", "pathname", "C|/x"],
  ["file:///p", "pathname", "/C|/x/../.."],
  ["file://h/p", "pathname", "C:"],
  ["http://a/p", "pathname", "/../x/./y/.."],
  ["http://a/p", "search", "#x?y"],
  ["http://a/p", "search", "??x"],
  ["foo://a/p", "search", "a'b"],
  ["http://a/p", "search", "a'b"],
  ["http://a/p?q", "search", ""],
  ["http://a/p#h", "hash", "##x"],
  ["http://a/p#h", "hash", ""],
  ["http://a/p#h", "hash", "a#b c"],
  ["mailto:a b %20?q#h", "hash", ""],
  ["mailto:a b ?q#h", "search", ""],
  ["mailto:a b ?q", "search", ""],
  ["mailto:a b #h", "hash", ""],
  ["mailto:a b #h", "search", "x"],
  ["mailto:a b ?q#h", "hash", ""],
  ["mailto:a  ?q", "search", ""],
  ["http://a/p", "href", " http://b/ "],
  ["http://a/p", "search", "\u0000x"],
  ["http://a/p", "hash", "\u0000x"],
  ["http://a/p", "pathname", "\u0000x "],
  ["http://a/p", "host", "a\u0000b"],
  ["sc://a/p", "host", "%zz"],
  ["sc://a/p", "host", "a%20b"],
  ["http://a/p", "host", "%41"],
  ["http://a/p", "host", "1.2.3"],
  ["http://a/p", "host", "xn--a.com"],
  ["http://a/p", "hostname", "XN--A.com"],
  ["web+x:/.//a", "pathname", "/b"],
  ["web+x:/.//a", "host", "h"],
  ["web+x://h//a", "host", ""],
];
for (const [b, k, v] of setCases) show("ws " + JSON.stringify([b, k, v]), () => { const u = new URL(b); u[k] = v; return parts(u); });

const J = (f) => () => JSON.stringify(f());
for (const k of ["href", "origin", "protocol", "username", "host", "port", "pathname", "search", "hash", "searchParams"]) {
  const d = Object.getOwnPropertyDescriptor(URL.prototype, k);
  show("recv get " + k + " {}", () => d.get.call({}));
  show("recv get " + k + " undefined", () => d.get.call(undefined));
  show("desc " + k, J(() => [typeof d.get, typeof d.set, d.enumerable, d.configurable, d.get.name, d.set && d.set.name]));
}
show("recv set href", () => Object.getOwnPropertyDescriptor(URL.prototype, "href").set.call({}, "x"));
show("recv set pathname", () => Object.getOwnPropertyDescriptor(URL.prototype, "pathname").set.call({}, "x"));
show("recv toString", () => URL.prototype.toString.call({}));
show("recv toJSON", () => URL.prototype.toJSON.call(1));
show("call without new", () => URL("http://a"));
show("own keys", J(() => Reflect.ownKeys(new URL("http://a"))));
show("proto names", J(() => Object.getOwnPropertyNames(URL.prototype)));
show("proto keys", J(() => Object.keys(URL.prototype)));
show("static keys", J(() => Object.keys(URL)));
show("lengths", J(() => [URL.length, URL.name, URL.canParse.length, URL.parse.length]));
show("ctor link", () => URL.prototype.constructor === URL && Object.getPrototypeOf(new URL("http://a")) === URL.prototype);
show("subclass", J(() => { class M extends URL { constructor(s) { super(s); this.x = 1; } get y() { return this.pathname + "!"; } } const m = new M("http://a/b"); return [m instanceof M, m instanceof URL, m.y, m.x, m.href, Object.keys(m)]; }));
show("subclass statics", J(() => { class M extends URL {} return [M.canParse("http://a"), M.parse("http://a/c") instanceof M, M.parse("http://a/c") instanceof URL]; }));
show("toStringTag", () => Object.prototype.toString.call(new URL("http://a")));
show("error base", J(() => { try { new URL("nope", "bad"); } catch (e) { return [e.name, e.code, e.message, e.input, e.base, Object.keys(e)]; } }));
show("error no base", J(() => { try { new URL("nope"); } catch (e) { return [Object.keys(e), "base" in e]; } }));
show("missing arg", () => new URL());
show("undefined input", () => new URL(undefined));
show("object input", () => new URL({ toString() { return "http://x/y"; } }).href);
show("url base", () => new URL("z", new URL("http://a/b/c")).href);
show("json", () => JSON.stringify({ u: new URL("http://a/") }));
show("spread", J(() => ({ ...new URL("http://a/") })));
show("in", J(() => ["href" in new URL("http://a"), "x" in new URL("http://a")]));
show("params follow href", J(() => { const u = new URL("http://a/?x=1"); const s = u.searchParams; u.href = "http://b/?y=2"; return [s.get("y"), s.get("x"), u.search]; }));
show("params same object", () => { const u = new URL("http://a/?x=1"); return u.searchParams === u.searchParams; });
show("params edit", J(() => { const u = new URL("http://a/?x=1"); u.searchParams.append("y", "a b"); const h1 = u.href; u.searchParams.delete("x"); u.searchParams.delete("y"); return [h1, u.href, u.search]; }));
show("params noop flush", J(() => { const u = new URL("http://a/?x=1"); u.searchParams.sort(); return [u.href, u.search, u.toString()]; }));
show("params then setter", J(() => { const u = new URL("http://a/?x=1"); u.searchParams.set("x", "2"); u.hash = "h"; return [u.href, u.searchParams.get("x")]; }));
show("search setter resets params", J(() => { const u = new URL("http://a/?x=1"); const s = u.searchParams; u.search = "?z=3"; return [s.get("z"), s.has("x"), u.href]; }));
show("parse invalid", () => URL.parse("nope"));
show("parse base", () => URL.parse("c", "http://a/b").href);
show("canParse", J(() => [URL.canParse("http://a"), URL.canParse("x", "bad"), URL.canParse("x", "http://a/")]));
show("inspect", () => require("node:util").inspect(new URL("http://u:p@a:81/b?c=d#e")));
show("structuredClone URL", () => structuredClone(new URL("http://a")));
show("structuredClone params", () => structuredClone(new URLSearchParams("a=1")));
show("structuredClone nested URL", () => structuredClone({ x: [new URL("http://a")] }));
show("structuredClone params subclass", () => { class P extends URLSearchParams {} return structuredClone(new P("a=1")); });
show("deep equal URL", J(() => { const u = require("node:util"); return [u.isDeepStrictEqual(new URL("http://a/"), new URL("http://a/")), u.isDeepStrictEqual(new URL("http://a/"), new URL("http://b/")), u.isDeepStrictEqual({ u: new URL("http://a/x") }, { u: new URL("http://a/y") })]; }));
show("format URL options", J(() => { const u = new URL("http://u:p@xn--n3h.example:81/b?c#d"); return [url.format(u), url.format(u, { auth: false }), url.format(u, { search: false, fragment: false }), url.format(u, { unicode: true }), url.format(new URL("file:///x?y#z"), { search: false }), url.format(new URL("mailto:a@b?c#d"), { fragment: false })]; }));
show("format URL bad options", () => url.format(new URL("http://a"), "x"));
const fastAbs = ["http://a.b/", "http://A.b/", "http://a.b:80/", "http://a.b:080/", "http://a.b:/", "http://@a/", "http://u:@a/", "http://:p@a/", "http://u:p:q@a/", "http://a@b@c/", "http://u%41:p%zz@a/", "http://1.2.3.4/", "http://1.2.3.04/", "http://0x7f.1/", "http://a.1/", "http://a.0x1/", "http://xn--a.com/", "http://a/./b", "http://a/b/..", "http://a/%2e/b", "http://a/b%2E", "http://a/.%2E/c", "http://a/b?c d", "http://a/b#c d", "http://a/b?c'd", "ws://a/b?c'd", "http://a/b\\c", "http://a/b c", "http://a/b\tc", "http://a/b`", "http://a/{}", "http://a/b|c^", "http://a", "http://a?x", "https://a:443/", "https://a:65536/", "https://a:65535/", "ws://a:0/", "ftp://a:21/", "ftp://a:22/", "http://a_b.c/", "http://a..b/", "http://a.b./", "file:///x", "HTTP://a/", "http://a/\u00e9", "http://a/?\u00e9", "http://a/#\u00e9", "http://a/ ", " http://a/", "http://a/\u007f", "http://a/?#", "http://a/#", "http://a/?", "http://a/b#c#d", "http://a/b?c?d", "http://a/b#c`", "http://a/b?c`"];
for (const s of fastAbs) show("fast abs " + JSON.stringify(s), () => parts(new URL(s)));
const relBases = ["https://example.com/api/v1/", "https://e.com/a/b", "https://e.com", "https://e.com/a/b?q#f", "http://u:p@e.com:81/x/y/", "ws://e/a/"];
const relInputs = ["users/1?q=A b", "users/1#f g", "users/./x", "users/%2e%2e/x", "a:b", "a1+.-:x", "1a:b", "c|d", "C:/x", " users", "users ", "users\ttab", "us\\ers", "x?a\tb", "x#a\nb", "?q", "#h", "//h/p", "/abs", "", ".", "..", "users/..", "\u00fc", "x?\u00fc", "x#\u00fc", "x?a'b", "x?a\"b<>", "x#a`b", "a/b/c?d#e", "%7e/x", "x y", "x\u0001", "a//b", "-", "+x:y", ".x", "x.", "..x"];
for (const b of relBases) for (const s of relInputs) show("fast rel " + JSON.stringify([s, b]), () => new URL(s, b).href);
show("fast rel url base", () => new URL("c?d", new URL("https://e.com/a/b")).href);
show("fast rel dirty base", () => { const b = new URL("https://e.com/a/b?x=1"); b.searchParams.append("y", "2"); return new URL("?z", b).href; });
show("fast rel base switch", J(() => [new URL("x", "https://a.com/p/").href, new URL("x", "https://b.com/q/").href, new URL("x", "https://a.com/p/").href]));
show("fast getters cached", J(() => { const u = new URL("https://u:p@a.com:8/b/c?d#e"); const r = [u.port, u.pathname]; u.pathname = "/zz"; r.push(u.pathname, u.search, u.href); u.port = "9"; r.push(u.port, u.host, u.href); return r; }));
