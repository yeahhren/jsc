(() => {
  const RAMP = " .:-=+*#%@";
  const STOPS = [[167, 139, 250], [244, 114, 182], [103, 232, 249]];

  function color(t) {
    t = Math.min(1, Math.max(0, t));
    const seg = t < 0.55 ? 0 : 1;
    const local = seg === 0 ? t / 0.55 : (t - 0.55) / 0.45;
    const a = STOPS[seg];
    const b = STOPS[seg + 1];
    return `rgb(${a.map((v, i) => Math.round(v + (b[i] - v) * local)).join(",")})`;
  }

  function sample(word, cols) {
    const rows = Math.round(cols * 0.16);
    const c = document.createElement("canvas");
    const scale = 4;
    c.width = cols * scale;
    c.height = rows * scale * 2;
    const g = c.getContext("2d");
    g.fillStyle = "#000";
    g.fillRect(0, 0, c.width, c.height);
    g.fillStyle = "#fff";
    g.textBaseline = "middle";
    g.textAlign = "center";
    let size = c.height * 0.95;
    g.font = `800 ${size}px "Arial Black", "Helvetica Neue", Arial, sans-serif`;
    const w = g.measureText(word).width;
    if (w > c.width * 0.98) {
      size *= (c.width * 0.98) / w;
      g.font = `800 ${size}px "Arial Black", "Helvetica Neue", Arial, sans-serif`;
    }
    g.fillText(word, c.width / 2, c.height / 2 + size * 0.04);
    const data = g.getImageData(0, 0, c.width, c.height).data;
    const cw = c.width / cols;
    const ch = c.height / rows;
    const grid = [];
    for (let y = 0; y < rows; y++) {
      const row = [];
      for (let x = 0; x < cols; x++) {
        let sum = 0;
        let n = 0;
        for (let sy = 0; sy < ch; sy += 2) {
          for (let sx = 0; sx < cw; sx += 2) {
            const px = Math.floor(x * cw + sx);
            const py = Math.floor(y * ch + sy);
            sum += data[(py * c.width + px) * 4];
            n++;
          }
        }
        row.push(sum / n / 255);
      }
      grid.push(row);
    }
    return grid;
  }

  function hero(el) {
    const word = el.dataset.word || "overture";
    const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
    let grid = [];
    let cols = 0;
    let spans = [];

    function layout() {
      const probe = document.createElement("span");
      probe.textContent = "M".repeat(10);
      el.appendChild(probe);
      const cw = probe.getBoundingClientRect().width / 10 || 7;
      el.removeChild(probe);
      const next = Math.max(40, Math.min(150, Math.floor(el.clientWidth / cw)));
      if (next === cols) return;
      cols = next;
      grid = sample(word, cols);
      el.textContent = "";
      spans = [];
      const frag = document.createDocumentFragment();
      for (let y = 0; y < grid.length; y++) {
        const line = [];
        for (let x = 0; x < cols; x++) {
          const s = document.createElement("span");
          s.style.color = color(x / cols);
          frag.appendChild(s);
          line.push(s);
        }
        frag.appendChild(document.createTextNode("\n"));
        spans.push(line);
      }
      el.appendChild(frag);
      draw(0);
    }

    function draw(t) {
      for (let y = 0; y < grid.length; y++) {
        const row = grid[y];
        const line = spans[y];
        for (let x = 0; x < cols; x++) {
          let v = row[x];
          if (v > 0.02) {
            const wave = Math.sin(x * 0.11 - y * 0.35 + t * 0.0016) * 0.5 + 0.5;
            v = Math.min(1, v * (0.55 + 0.45 * wave) + 0.08);
          } else {
            const dust = Math.sin(x * 12.9898 + y * 78.233 + Math.floor(t / 900)) * 43758.5453;
            v = dust - Math.floor(dust) > 0.985 ? 0.12 : 0;
          }
          const ch = RAMP[Math.min(RAMP.length - 1, Math.floor(v * RAMP.length))];
          if (line[x].textContent !== ch) line[x].textContent = ch;
        }
      }
    }

    layout();
    addEventListener("resize", () => layout());
    if (reduce) return;
    let last = 0;
    const tick = (t) => {
      if (t - last > 70 && !document.hidden) {
        draw(t);
        last = t;
      }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }

  document.querySelectorAll("[data-ascii]").forEach(hero);

  document.querySelectorAll(".tabs").forEach((tabs) => {
    const box = tabs.parentElement;
    tabs.querySelectorAll("button").forEach((b) => {
      b.addEventListener("click", () => {
        tabs.querySelectorAll("button").forEach((o) => o.setAttribute("aria-selected", String(o === b)));
        box.querySelectorAll(".cmd").forEach((c) => c.classList.toggle("on", c.dataset.os === b.dataset.os));
      });
    });
    const win = /Win/.test(navigator.platform || navigator.userAgent);
    const pick = tabs.querySelector(`button[data-os="${win ? "windows" : "unix"}"]`);
    if (pick) pick.click();
  });

  function copy(btn, text) {
    navigator.clipboard.writeText(text).then(() => {
      const old = btn.textContent;
      btn.textContent = "[Copied]";
      setTimeout(() => (btn.textContent = old), 1200);
    });
  }
  document.querySelectorAll(".cmd").forEach((c) => {
    const btn = c.querySelector(".copy");
    if (btn) btn.addEventListener("click", () => copy(btn, c.querySelector("code").textContent));
  });
  document.querySelectorAll(".article pre").forEach((pre) => {
    const code = pre.querySelector("code");
    if (!code || !navigator.clipboard) return;
    const btn = document.createElement("button");
    btn.className = "copy";
    btn.textContent = "[Copy]";
    btn.addEventListener("click", () => copy(btn, code.textContent.replace(/^\$ /gm, "")));
    pre.appendChild(btn);
  });
})();
