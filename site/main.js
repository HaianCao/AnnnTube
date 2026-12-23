{
  const calm = matchMedia("(prefers-reduced-motion:reduce)").matches;
  const root = document.documentElement;
  const $ = (s, at = document) => at.querySelector(s), $$ = (s, at = document) => at.querySelectorAll(s);

  const store = (v) => {
    try { return v ? localStorage.setItem("lang", v) : localStorage.getItem("lang"); } catch { return null; }
  };
  const setLang = (l) => {
    root.lang = l;
    document.title = l === "vi" ? "AnnnTube: chỗ xem video của riêng bạn" : "AnnnTube: your own place to watch";
  };
  setLang(store() || (/^vi/i.test(navigator.language) ? "vi" : "en"));
  $(".lang").onclick = () => {
    setLang(root.lang === "vi" ? "en" : "vi");
    store(root.lang);
    reel();
  };

  // Behind the first screen the app plays without sound, only while it is seen.
  // Someone who asked for less movement or less data gets a still picture.
  const hero = $("#hero"), still = $("#still");
  let run = !calm && !navigator.connection?.saveData, seen1 = true;
  const reel = () => {
    still.setAttribute("aria-pressed", !run);
    $$(".reel").forEach((v) => {
      if (!run || !seen1 || film.open || v.lang !== root.lang) return v.pause();
      if (!v.src) v.src = v.dataset.src;
      v.play().catch(() => {});
    });
  };
  still.hidden = false;
  still.onclick = () => {
    run = !run;
    reel();
  };

  // The whole film opens over the page, with its sound.
  const film = $("#film");
  $("#play").onclick = () => {
    film.showModal();
    reel();
    $(`video[lang=${root.lang}]`, film).play().catch(() => {});
  };
  film.onclose = () => {
    $$("video", film).forEach((v) => v.pause());
    reel();
  };
  film.onclick = (e) => {
    if (e.target === film || e.target.closest(".shut")) film.close();
  };
  if ("IntersectionObserver" in window)
    new IntersectionObserver(([e]) => {
      seen1 = e.isIntersecting;
      reel();
    }).observe(hero);
  else reel();

  addEventListener("scroll", () => root.classList.toggle("scrolled", scrollY > 24), { passive: true });
  root.classList.toggle("scrolled", scrollY > 24);

  // Pieces come into focus once, when they enter the screen.
  if (!calm && "IntersectionObserver" in window) {
    const seen = new IntersectionObserver(
      (all) => all.forEach((e) => {
        if (!e.isIntersecting) return;
        e.target.classList.add("in");
        seen.unobserve(e.target);
      }),
      { rootMargin: "0px 0px -9% 0px" },
    );
    $$("main h2,main .big,.cmp,.eyes,.levels,.kinds article,.pick,.days article,.two>div,.os a,.end h2").forEach((e) => {
      e.classList.add("rv");
      const kin = [...e.parentElement.children].filter((x) => x.tagName === e.tagName);
      if (kin.length > 1) e.style.setProperty("--i", kin.indexOf(e) % 3);
      seen.observe(e);
    });
    root.classList.add("js");
  }

  // Panels are lit from where the pointer is.
  $$(".kinds article,.days article,.levels button,.two>div,.os a").forEach((e) => e.classList.add("lit"));
  addEventListener("pointermove", (e) => {
    const p = e.target.closest?.(".lit");
    if (!p) return;
    const r = p.getBoundingClientRect();
    p.style.setProperty("--mx", e.clientX - r.left + "px");
    p.style.setProperty("--my", e.clientY - r.top + "px");
  }, { passive: true });

  // The comparison: it sharpens the frame once by itself, then waits for a hand.
  const sides = $("#sides"), cmp = $("#cmp");
  let held = calm;
  const split = (v) => sides.style.setProperty("--at", v + "%");
  cmp.value = 50;
  cmp.oninput = () => {
    held = true;
    split(+cmp.value);
  };
  if (!calm && "IntersectionObserver" in window) {
    split(96);
    const eye = new IntersectionObserver(([e]) => {
      if (!e.isIntersecting) return;
      eye.disconnect();
      const t0 = performance.now();
      const sweep = (t) => {
        if (held) return;
        const k = Math.min(1, Math.max(0, (t - t0 - 500) / 2300)), v = 96 - 46 * (1 - (1 - k) ** 4);
        split(v);
        cmp.value = v;
        if (k < 1) requestAnimationFrame(sweep);
      };
      requestAnimationFrame(sweep);
    }, { threshold: 0.45 });
    eye.observe(sides);
  }

  // Lights in the air.
  const lights = (box, { count, colours }) => {
    if (calm) return;
    const cv = document.createElement("canvas"), g = cv.getContext("2d");
    cv.setAttribute("aria-hidden", "true");
    box.append(cv);
    let w, h, on = false;
    const size = () => {
      const d = Math.min(devicePixelRatio, 1.5);
      w = box.clientWidth;
      h = box.clientHeight;
      cv.width = w * d;
      cv.height = h * d;
      g.setTransform(d, 0, 0, d, 0, 0);
    };
    new ResizeObserver(size).observe(box);
    const dot = (rgb) => {
      const c = document.createElement("canvas"), x = c.getContext("2d"), q = x.createRadialGradient(64, 64, 0, 64, 64, 64);
      c.width = c.height = 128;
      const stops = [[0, 1], [0.1, 0.95], [0.2, 0.34], [0.5, 0.09], [1, 0]];
      stops.forEach(([o, a]) => q.addColorStop(o, `rgba(${rgb},${a})`));
      x.fillStyle = q;
      x.fillRect(0, 0, 128, 128);
      return c;
    };
    const dots = colours.map(dot);
    const all = Array.from({ length: innerWidth < 700 ? count / 2 : count }, (_, i) => ({
      x: Math.random(), y: Math.random(), z: 0.35 + Math.random() * 0.65, p: Math.random() * 7, c: i % colours.length,
    }));
    const draw = (t) => {
      if (!on) return;
      g.clearRect(0, 0, w, h);
      g.globalCompositeOperation = "lighter";
      for (const m of all) {
        const y = 1 - ((m.y + (t / 1000) * 0.011 * m.z) % 1), x = (m.x + 0.018 * Math.sin(t / 3800 + m.p)) * w;
        const r = 15 * m.z;
        g.globalAlpha = Math.min(1, y * 5) * Math.min(1, (1 - y) * 7) * (0.62 + 0.38 * Math.sin(t / 900 + m.p * 3));
        g.drawImage(dots[m.c], x - r, y * h - r, r * 2, r * 2);
      }
      requestAnimationFrame(draw);
    };
    new IntersectionObserver(([e]) => {
      if (e.isIntersecting === on) return;
      on = e.isIntersecting;
      if (on) requestAnimationFrame(draw);
    }).observe(box);
  };
  lights($(".get"), { count: 44, colours: ["255,226,160", "255,190,110"] });

  // Swaps a picture by drawing the next one over it.
  const swap = async (img, src, frames, line) => {
    if (img.getAttribute("src") === src) return;
    const next = img.cloneNode();
    next.removeAttribute("id");
    next.removeAttribute("loading");
    next.src = src;
    next.classList.add("over");
    const job = (img.job = {});
    await next.decode().catch(() => {});
    if (img.job !== job) return;
    const box = img.parentElement, o = { duration: 850, easing: "cubic-bezier(.6,0,.2,1)" };
    if (!calm) {
      $$(".over,.scan", box).forEach((e) => e.remove());
      box.append(next);
      if (line) {
        const s = document.createElement("i");
        s.className = "scan";
        box.append(s);
        s.animate([{ left: 0 }, { left: "100%" }], o).finished.then(() => s.remove(), () => {});
      }
      await next.animate(frames, o).finished.catch(() => {});
      if (img.job !== job) return;
    }
    img.src = src;
    await img.decode().catch(() => {});
    next.remove();
  };
  const press = (box, b) => $$("button", box).forEach((x) => x.setAttribute("aria-pressed", x === b));
  const aura = (sel, src) => $$(sel).forEach((e) => (e.style.backgroundImage = `url(${src})`));

  $("#levels").onclick = (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    press($("#levels"), b);
    $("#eye-name").innerHTML = $("strong", b).innerHTML;
    swap($("#eye"), `img/eye-${b.dataset.l}.webp`, [{ clipPath: "inset(0 100% 0 0)" }, { clipPath: "inset(0 0 0 0)" }], true);
  };
  for (const l of ["light", "strong"]) new Image().src = `img/eye-${l}.webp`;

  $("#pick").onclick = (e) => {
    const b = e.target.closest("button");
    if (!b) return;
    press($("#pick"), b);
    $(".look").dataset.t = b.dataset.t;
    const [vi, en = vi] = b.getAttribute("aria-label").split(" / ");
    $("#look-name").innerHTML = `<span lang="vi">${vi}</span><span lang="en">${en}</span>`;
    // The new look spreads from the colour that was pressed.
    const r = $(".win .clip").getBoundingClientRect(), q = b.getBoundingClientRect();
    const p = `${q.left + q.width / 2 - r.left}px ${q.top + q.height / 2 - r.top}px`;
    $$(".win img:not(.over)").forEach((i) =>
      swap(i, `img/theme-${b.dataset.t}-${i.dataset.l}.webp`, [{ clipPath: `circle(0 at ${p})` }, { clipPath: `circle(150% at ${p})` }]));
    aura(".win .aura", `img/theme-${b.dataset.t}-vi.webp`);
  };

  // Each row of source names is repeated until it is wide enough to loop.
  const belt = () =>
    $$("#belt ul").forEach((ul) => {
      ul.querySelectorAll("[aria-hidden]").forEach((li) => li.remove());
      const own = [...ul.children];
      for (let i = 1; i < 6; i++)
        for (const li of own) {
          const copy = li.cloneNode(true);
          copy.setAttribute("aria-hidden", "true");
          ul.append(copy);
        }
    });
  belt();
  // The names and the number follow the extension catalog.
  fetch("https://raw.githubusercontent.com/HaianCao/annntube-extensions/main/registry.json")
    .then((r) => (r.ok ? r.json() : []))
    .then((all) => {
      if (!all.length) return;
      $$(".count").forEach((e) => (e.textContent = all.length));
      const shown = new Set([...$$("#belt li")].map((li) => li.dataset.id));
      const fresh = all.filter((x) => !shown.has(x.id));
      fresh.forEach((x, i) => {
        const li = document.createElement("li");
        li.dataset.id = x.id;
        li.textContent = x.name;
        if (x.icon_svg) {
          const img = new Image(72, 72);
          img.alt = "";
          img.src = "data:image/svg+xml," + encodeURIComponent(x.icon_svg.trim());
          li.prepend(img);
        }
        $$("#belt ul")[i % 2].prepend(li);
      });
      if (fresh.length) belt();
    })
    .catch(() => {});

  // The big buttons follow the visitor's system; a phone is sent to the list.
  const ua = navigator.userAgent;
  const phone = /Android|iPhone|iPad/i.test(ua) || (/Mac/.test(ua) && navigator.maxTouchPoints > 1);
  const os = /Mac/.test(ua) ? "macOS" : /Linux|X11/.test(ua) ? "Linux" : "Windows";
  if (phone) {
    $$("[data-main]").forEach((a) => {
      a.href = "#download";
      delete a.dataset.f;
      a.innerHTML = '<span lang="vi">Tải miễn phí cho máy tính</span><span lang="en">Free download for computers</span>';
    });
  } else {
    const own = $(`[data-os="${os}"]`);
    own.classList.add("mine");
    $$("[data-main]").forEach((a) => {
      a.href = own.href;
      a.dataset.f = own.dataset.f;
    });
    $$(".os-name").forEach((e) => (e.textContent = os === "macOS" ? "Mac" : os));
  }

  // The links in the page are those of the version it was written for; when
  // GitHub answers, they move to the newest one that has all of its files.
  const files = "https://github.com/HaianCao/AnnnTube/releases/download/";
  fetch("https://api.github.com/repos/HaianCao/AnnnTube/releases?per_page=5")
    .then((r) => (r.ok ? r.json() : []))
    .then((releases) => {
      const need = [...new Set([...$$("[data-f]")].map((a) => a.dataset.f))];
      for (const r of releases) {
        const at = {};
        for (const { name, browser_download_url: url } of r.assets) {
          const f = need.find((f) => name.endsWith("." + f));
          if (f && url.startsWith(files)) at[f] = url;
        }
        if (r.draft || need.some((f) => !at[f])) continue;
        $$("[data-f]").forEach((a) => (a.href = at[a.dataset.f]));
        $$(".ver").forEach((e) => (e.textContent = r.tag_name.replace(/^v/, "")));
        $$(".beta").forEach((e) => (e.hidden = !r.prerelease));
        break;
      }
    })
    .catch(() => {});
}
