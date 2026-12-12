import React from "react";
import { renderToString, renderToStaticMarkup } from "react-dom/server";

const h = React.createElement;
const { createContext, useContext, useMemo, useState, useId, Fragment, memo, forwardRef } = React;

let seed = 2718;
function rnd() {
  seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff;
  return seed / 0x80000000;
}

const ThemeContext = createContext({ mode: "light", accent: "#0af" });
const UserContext = createContext(null);

function Avatar({ user, size = 32 }) {
  const theme = useContext(ThemeContext);
  return h("img", { className: "avatar", src: `https://cdn.example.com/u/${user.id}.png?s=${size}`, alt: user.name, width: size, height: size, style: { borderColor: theme.accent, borderRadius: size / 2 } });
}

const Button = forwardRef(function Button({ variant = "primary", children, ...rest }, ref) {
  return h("button", { ref, className: `btn btn-${variant}`, type: "button", ...rest }, children);
});

function Nav({ links }) {
  const user = useContext(UserContext);
  return h("nav", { className: "nav" },
    h("ul", null, links.map((l) => h("li", { key: l.href, className: l.active ? "active" : undefined }, h("a", { href: l.href }, l.label)))),
    user ? h("div", { className: "me" }, h(Avatar, { user, size: 24 }), h("span", null, user.name)) : h(Button, { variant: "ghost" }, "Sign in"));
}

const PostCard = memo(function PostCard({ post }) {
  const id = useId();
  const [expanded] = useState(post.body.length < 80);
  const words = useMemo(() => post.body.split(" ").length, [post.body]);
  return h("article", { className: "card", "aria-labelledby": id, "data-score": post.score },
    h("header", null, h(Avatar, { user: post.author }), h("h2", { id }, post.title), h("time", { dateTime: new Date(post.at).toISOString() }, new Date(post.at).toISOString().slice(0, 10))),
    expanded ? h("p", null, post.body) : h("p", null, post.body.slice(0, 77), "…"),
    h("footer", null,
      h("span", { className: "words" }, words, " words"),
      post.tags.length > 0 && h("ul", { className: "tags" }, post.tags.map((t) => h("li", { key: t }, "#", t))),
      h(Button, { variant: "link", "data-post": post.id }, post.comments, " comments"),
      post.html ? h("div", { className: "embed", dangerouslySetInnerHTML: { __html: post.html } }) : null));
});

function Sidebar({ trending }) {
  return h("aside", null, h("h3", null, "Trending"), h("ol", null, trending.map((t, i) => h(Fragment, { key: t.tag }, h("li", { value: i + 1 }, t.tag, " ", h("small", null, "(", t.count, ")"))))));
}

function Layout({ title, children, links, trending }) {
  return h("html", { lang: "en" },
    h("head", null, h("meta", { charSet: "utf-8" }), h("title", null, title), h("link", { rel: "stylesheet", href: "/app.css" })),
    h("body", null, h(Nav, { links }), h("main", null, h("div", { className: "feed" }, children), h(Sidebar, { trending })), h("footer", null, "© 2026 Example & Co. <script>")));
}

function Page({ data }) {
  return h(ThemeContext.Provider, { value: data.theme },
    h(UserContext.Provider, { value: data.user },
      h(Layout, { title: data.title, links: data.links, trending: data.trending }, data.posts.map((p) => h(PostCard, { key: p.id, post: p })))));
}

const NAMES = ["Ada", "Linus", "Grace", "Ken", "Barbara", "Dennis", "Margaret", "Bjarne"];
const WORDS = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua <b> & \"quote\"".split(" ");
const users = NAMES.map((n, i) => ({ id: i + 1, name: n + " O'Neil" }));
function body() {
  const n = 5 + ((rnd() * 40) | 0);
  const w = [];
  for (let i = 0; i < n; i++) w.push(WORDS[(rnd() * WORDS.length) | 0]);
  return w.join(" ");
}
const pages = [];
for (let p = 0; p < 30; p++) {
  const posts = [];
  for (let i = 0; i < 25; i++) {
    posts.push({ id: p * 100 + i, title: "Post " + i + ": " + body().slice(0, 30), body: body(), author: users[(rnd() * users.length) | 0], at: 1700000000000 + ((rnd() * 1e10) | 0), score: (rnd() * 1000) | 0, comments: (rnd() * 50) | 0, tags: ["js", "rust", "aot", "ssr"].filter(() => rnd() < 0.3), html: rnd() < 0.1 ? "<iframe src=\"/e/" + i + "\"></iframe>" : null });
  }
  pages.push({
    title: "Feed page " + p,
    theme: p % 2 ? { mode: "dark", accent: "#f0a" } : { mode: "light", accent: "#0af" },
    user: p % 4 === 0 ? null : users[p % users.length],
    links: [{ href: "/", label: "Home", active: p === 0 }, { href: "/explore", label: "Explore" }, { href: "/settings", label: "Settings & privacy" }],
    trending: [{ tag: "overture", count: 120 + p }, { tag: "bun", count: 90 }, { tag: "node", count: 75 }],
    posts,
  });
}

const reps = Number(globalThis.process?.argv?.[2] ?? 40);
const t = Date.now();
let hsh = 2166136261;
let total = 0;
let warm = t;
for (let rep = 0; rep < reps; rep++) {
  if (rep === reps >> 1) warm = Date.now();
  for (let p = 0; p < pages.length; p++) {
    const html = rep & 1 ? renderToStaticMarkup(h(Page, { data: pages[p] })) : renderToString(h(Page, { data: pages[p] }));
    total += html.length;
    if (rep < 2) for (let i = 0; i < html.length; i++) hsh = Math.imul(hsh ^ html.charCodeAt(i), 16777619);
  }
}
const end = Date.now();
console.log("react_ssr", hsh >>> 0, total, end - t, end - warm);
