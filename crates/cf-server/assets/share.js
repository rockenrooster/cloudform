// Share page: grid with instant blurred placeholders, swipe-through viewer, video playback.
'use strict';
(function () {
  const cantPlay = (downloads) => {
    const n = document.createElement('div');
    n.className = 'note';
    n.textContent = downloads ? "This video can't play in your browser. Download it to watch." : "This video can't play in your browser.";
    return n;
  };
  // A link's only video, on the page itself. (It may have given up before this script ran.)
  const one = document.querySelector('.one video');
  if (one) {
    const say = () => one.after(cantPlay(document.querySelector('.top a[download]')));
    if (one.error) say();
    else one.onerror = say;
    return;
  }
  const data = JSON.parse(document.getElementById('items').textContent);
  const grid = document.getElementById('grid');
  const viewer = document.getElementById('viewer');
  if (!grid || !viewer) return;
  const base = '/s/' + data.token;
  const items = data.items;

  // --- Thumbhash → data URL (algorithm from the thumbhash project, MIT) ---
  function b64bytes(s) {
    const bin = atob(s);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }
  function decodeHash(hash) {
    const h24 = hash[0] | (hash[1] << 8) | (hash[2] << 16);
    const h16 = hash[3] | (hash[4] << 8);
    const lDc = (h24 & 63) / 63, pDc = ((h24 >> 6) & 63) / 31.5 - 1, qDc = ((h24 >> 12) & 63) / 31.5 - 1;
    const lScale = ((h24 >> 18) & 31) / 31, alpha = h24 >> 23;
    const pScale = ((h16 >> 3) & 63) / 63, qScale = ((h16 >> 9) & 63) / 63, land = h16 >> 15;
    const lx = Math.max(3, land ? (alpha ? 5 : 7) : h16 & 7);
    const ly = Math.max(3, land ? h16 & 7 : alpha ? 5 : 7);
    const aDc = alpha ? (hash[5] & 15) / 15 : 1, aScale = (hash[5] >> 4) / 15;
    let idx = 0;
    const start = alpha ? 6 : 5;
    const channel = (nx, ny, scale) => {
      const ac = [];
      for (let cy = 0; cy < ny; cy++)
        for (let cx = cy ? 0 : 1; cx * ny < nx * (ny - cy); cx++, idx++)
          ac.push((((hash[start + (idx >> 1)] >> ((idx & 1) << 2)) & 15) / 7.5 - 1) * scale);
      return ac;
    };
    const lAc = channel(lx, ly, lScale), pAc = channel(3, 3, pScale * 1.25), qAc = channel(3, 3, qScale * 1.25);
    const aAc = alpha ? channel(5, 5, aScale) : null;
    const ratio = (land ? (alpha ? 5 : 7) : hash[3] & 7) / (land ? hash[3] & 7 : alpha ? 5 : 7);
    const w = Math.round(ratio > 1 ? 32 : 32 * ratio), h = Math.round(ratio > 1 ? 32 / ratio : 32);
    const px = new Uint8ClampedArray(w * h * 4), fx = [], fy = [];
    for (let y = 0, i = 0; y < h; y++) {
      for (let x = 0; x < w; x++, i += 4) {
        let l = lDc, p = pDc, q = qDc, a = aDc;
        for (let c = 0, n = Math.max(lx, alpha ? 5 : 3); c < n; c++) fx[c] = Math.cos((Math.PI / w) * (x + 0.5) * c);
        for (let c = 0, n = Math.max(ly, alpha ? 5 : 3); c < n; c++) fy[c] = Math.cos((Math.PI / h) * (y + 0.5) * c);
        for (let cy = 0, j = 0; cy < ly; cy++)
          for (let cx = cy ? 0 : 1, f2 = fy[cy] * 2; cx * ly < lx * (ly - cy); cx++, j++) l += lAc[j] * fx[cx] * f2;
        for (let cy = 0, j = 0; cy < 3; cy++)
          for (let cx = cy ? 0 : 1, f2 = fy[cy] * 2; cx < 3 - cy; cx++, j++) { const f = fx[cx] * f2; p += pAc[j] * f; q += qAc[j] * f; }
        if (aAc)
          for (let cy = 0, j = 0; cy < 5; cy++)
            for (let cx = cy ? 0 : 1, f2 = fy[cy] * 2; cx < 5 - cy; cx++, j++) a += aAc[j] * fx[cx] * f2;
        const b = l - (2 / 3) * p, r = (3 * l - b + q) / 2, g = r - q;
        px[i] = 255 * Math.min(1, r); px[i + 1] = 255 * Math.min(1, g); px[i + 2] = 255 * Math.min(1, b); px[i + 3] = 255 * Math.min(1, a);
      }
    }
    const canvas = document.createElement('canvas');
    canvas.width = w; canvas.height = h;
    canvas.getContext('2d').putImageData(new ImageData(px, w, h), 0, 0);
    return canvas.toDataURL();
  }

  // --- Grid ---
  const playIcon = '<svg viewBox="0 0 24 24" width="14" height="14" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>';
  const fmtDur = (ms) => { const s = Math.round(ms / 1000); return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0'); };
  const io = new IntersectionObserver((entries) => {
    for (const e of entries) {
      if (!e.isIntersecting) continue;
      const cell = e.target; io.unobserve(cell);
      const it = items[+cell.dataset.i];
      if (it.thumbhash) { try { cell.style.backgroundImage = 'url(' + decodeHash(b64bytes(it.thumbhash)) + ')'; } catch (_) {} }
      const img = cell.querySelector('img');
      img.src = base + '/t/' + it.uid + '?v=' + it.thumb_v;
    }
  }, { rootMargin: '600px' });
  items.forEach((it, i) => {
    const b = document.createElement('button');
    b.className = 'cell'; b.dataset.i = i;
    b.setAttribute('aria-label', (it.kind === 'video' ? 'Video ' : 'Photo ') + (i + 1) + ' of ' + items.length);
    const img = document.createElement('img');
    img.alt = ''; img.decoding = 'async';
    img.onload = () => img.classList.add('loaded');
    b.appendChild(img);
    if (it.kind === 'video') {
      const badge = document.createElement('span');
      badge.className = 'badge';
      badge.innerHTML = playIcon + (it.duration_ms ? fmtDur(it.duration_ms) : '');
      b.appendChild(badge);
    }
    b.addEventListener('click', () => open(i));
    grid.appendChild(b);
    io.observe(b);
  });

  // --- Viewer ---
  const stage = viewer.querySelector('.stage');
  const count = viewer.querySelector('.count');
  const dl = viewer.querySelector('[data-act=download]');
  let cur = -1, idleTimer = 0;
  const previewSize = () => {
    const want = Math.max(innerWidth, innerHeight) * (devicePixelRatio || 1);
    return [1080, 1600, 2160, 4096].find((s) => s >= want) || 4096;
  };
  function show(i) {
    cur = (i + items.length) % items.length;
    const it = items[cur];
    stage.textContent = '';
    count.textContent = (cur + 1) + ' / ' + items.length;
    if (it.kind === 'video') {
      const v = document.createElement('video');
      v.controls = true; v.playsInline = true; v.preload = 'metadata'; v.autoplay = true;
      v.poster = base + '/p/' + it.uid + '?size=1080&v=' + it.thumb_v;
      v.src = base + '/o/' + it.uid + '?v=' + it.thumb_v;
      v.onerror = () => stage.appendChild(cantPlay(data.allow_download));
      stage.appendChild(v);
    } else {
      const img = document.createElement('img');
      img.alt = 'Photo ' + (cur + 1);
      if (it.thumbhash) { try { img.src = decodeHash(b64bytes(it.thumbhash)); } catch (_) {} }
      const full = new Image();
      full.onload = () => { if (items[cur] === it) img.src = full.src; };
      full.src = base + '/p/' + it.uid + '?size=' + previewSize() + '&v=' + it.thumb_v;
      stage.appendChild(img);
      // Warm the neighbours.
      [cur + 1, cur - 1].forEach((n) => { const o = items[(n + items.length) % items.length]; if (o.kind !== 'video') new Image().src = base + '/p/' + o.uid + '?size=' + previewSize() + '&v=' + o.thumb_v; });
    }
    if (dl) dl.href = base + '/o/' + it.uid + '?download=1&v=' + it.thumb_v;
    wake();
  }
  function open(i) {
    viewer.classList.add('open');
    document.body.style.overflow = 'hidden';
    history.pushState({ viewer: true }, '');
    show(i);
    viewer.querySelector('[data-act=close]').focus();
  }
  function close(fromPop) {
    if (!viewer.classList.contains('open')) return;
    viewer.classList.remove('open');
    stage.textContent = '';
    document.body.style.overflow = '';
    const cell = grid.children[cur];
    if (cell) cell.focus();
    if (!fromPop) history.back();
  }
  function wake() {
    viewer.classList.remove('idle');
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => viewer.classList.add('idle'), 2500);
  }
  addEventListener('popstate', () => close(true));
  viewer.querySelector('[data-act=close]').addEventListener('click', () => close(false));
  viewer.querySelector('.prev').addEventListener('click', () => show(cur - 1));
  viewer.querySelector('.next').addEventListener('click', () => show(cur + 1));
  viewer.addEventListener('mousemove', wake);
  addEventListener('keydown', (e) => {
    if (!viewer.classList.contains('open')) return;
    if (e.key === 'ArrowRight') show(cur + 1);
    else if (e.key === 'ArrowLeft') show(cur - 1);
    else if (e.key === 'Escape') close(false);
  });
  // Swipe left/right to move, down to close.
  let sx = 0, sy = 0, tracking = false;
  stage.addEventListener('touchstart', (e) => { if (e.touches.length !== 1) return; tracking = true; sx = e.touches[0].clientX; sy = e.touches[0].clientY; wake(); }, { passive: true });
  stage.addEventListener('touchend', (e) => {
    if (!tracking) return; tracking = false;
    const dx = e.changedTouches[0].clientX - sx, dy = e.changedTouches[0].clientY - sy;
    if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy)) show(cur + (dx < 0 ? 1 : -1));
    else if (dy > 90 && Math.abs(dy) > Math.abs(dx)) close(false);
  });
  stage.addEventListener('click', (e) => { if (e.target === stage) close(false); });
})();
