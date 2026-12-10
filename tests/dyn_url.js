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
