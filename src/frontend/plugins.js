// Pear Desktop Rust - Renderer Plugins (Trusted-Types-Safe, Lazy AudioContext)
(function () {
  if (window.__PEAR_PLUGINS__) return;

  const EQ_FREQS = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

  const sourceNodeCache = new WeakMap();

  const runtime = {
    config: { options: {}, plugins: {} },
    ctrl: null,
    audioCtx: null,
    sourceNode: null,
    eqFilters: [],
    compressorNode: null,
    analyserNode: null,
    connectedVideo: null,
    sbSegments: [],
    sbVideoId: "",
    currentVideoId: "",
    lastSkippedKey: "",
    lyricsData: null,
    activeLyricIdx: -1,
    clockTimer: null,
    vizRaf: 0,
    coldStartPaused: false,
    crossfadeTimer: null,
    silenceSinceMs: 0,
    silenceSkipping: false,
    silenceBuf: null,
    userTargetVolume: null,
    cachedAccent: "#7ae582",
    colorSeq: 0,
    lastNavSig: "",
    lastPillsSig: "",
    wheelBar: null,
    wheelHandler: null,
  };

  function isEnabled(id) {
    return Boolean(runtime.config && runtime.config.plugins && runtime.config.plugins[id] && runtime.config.plugins[id].enabled);
  }

  function pCfg(id) {
    return (runtime.config && runtime.config.plugins && runtime.config.plugins[id]) || {};
  }

  function needsAudioGraph() {
    return (
      isEnabled("equalizer") ||
      isEnabled("audio-compressor") ||
      isEnabled("skip-silences") ||
      isEnabled("visualizer")
    );
  }

  function resetAudioProcessingNodes() {
    if (Array.isArray(runtime.eqFilters)) {
      runtime.eqFilters.forEach((filter) => {
        filter.gain.value = 0;
      });
    }
    if (runtime.compressorNode) {
      runtime.compressorNode.threshold.value = 0;
      runtime.compressorNode.ratio.value = 1;
    }
  }

  function disconnectAudioNodes() {
    if (runtime.sourceNode) {
      try { runtime.sourceNode.disconnect(); } catch (_) {}
    }
    if (Array.isArray(runtime.eqFilters)) {
      runtime.eqFilters.forEach((f) => {
        try { f.disconnect(); } catch (_) {}
      });
    }
    if (runtime.compressorNode) {
      try { runtime.compressorNode.disconnect(); } catch (_) {}
    }
    if (runtime.analyserNode) {
      try { runtime.analyserNode.disconnect(); } catch (_) {}
    }
  }

  function ensureAudioGraph(video) {
    if (!video) return;
    if (!needsAudioGraph()) {
      if (runtime.audioCtx && sourceNodeCache.has(video)) {
        const cachedSource = sourceNodeCache.get(video);
        disconnectAudioNodes();
        try {
          cachedSource.disconnect();
          cachedSource.connect(runtime.audioCtx.destination);
        } catch (_) {}
        runtime.sourceNode = cachedSource;
        runtime.connectedVideo = video;
      }
      resetAudioProcessingNodes();
      return;
    }
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return;

    try {
      if (!runtime.audioCtx) {
        runtime.audioCtx = new AudioCtx();
      }
      if (runtime.audioCtx.state === "suspended" && !video.paused) {
        runtime.audioCtx.resume().catch(() => {});
      }

      let source = sourceNodeCache.get(video);
      if (!source) {
        source = runtime.audioCtx.createMediaElementSource(video);
        sourceNodeCache.set(video, source);
      }

      if (!runtime.eqFilters.length) {
        runtime.eqFilters = EQ_FREQS.map((freq, idx) => {
          const f = runtime.audioCtx.createBiquadFilter();
          f.type = idx === 0 ? "lowshelf" : idx === EQ_FREQS.length - 1 ? "highshelf" : "peaking";
          f.frequency.value = freq;
          f.Q.value = 1.0;
          f.gain.value = 0;
          return f;
        });
      }
      if (!runtime.compressorNode) {
        runtime.compressorNode = runtime.audioCtx.createDynamicsCompressor();
      }
      if (!runtime.analyserNode) {
        runtime.analyserNode = runtime.audioCtx.createAnalyser();
        runtime.analyserNode.fftSize = 128;
      }

      disconnectAudioNodes();
      runtime.sourceNode = source;
      runtime.connectedVideo = video;

      let prev = source;
      if (isEnabled("equalizer")) {
        for (const f of runtime.eqFilters) {
          prev.connect(f);
          prev = f;
        }
      }
      if (isEnabled("audio-compressor")) {
        prev.connect(runtime.compressorNode);
        prev = runtime.compressorNode;
      }
      if (isEnabled("visualizer") || isEnabled("skip-silences")) {
        prev.connect(runtime.analyserNode);
        prev = runtime.analyserNode;
      }
      prev.connect(runtime.audioCtx.destination);

      // Apply Equalizer gains
      const eq = pCfg("equalizer");
      const bands = Array.isArray(eq.bands) ? eq.bands : [];
      runtime.eqFilters.forEach((filter, i) => {
        filter.gain.value = isEnabled("equalizer") ? Number(bands[i] || 0) : 0;
      });

      // Apply Audio Compressor
      if (runtime.compressorNode) {
        if (isEnabled("audio-compressor")) {
          runtime.compressorNode.threshold.value = -24;
          runtime.compressorNode.ratio.value = 6;
          runtime.compressorNode.attack.value = 0.003;
          runtime.compressorNode.release.value = 0.25;
        } else {
          runtime.compressorNode.threshold.value = 0;
          runtime.compressorNode.ratio.value = 1;
        }
      }
    } catch (_) {}
  }

  function applyCssPluginClasses() {
    const root = document.documentElement;
    if (!root) return;
    root.classList.toggle("pear-blur-navbar", isEnabled("blur-nav-bar"));
    root.classList.toggle("pear-transparent-player", isEnabled("transparent-player"));
    root.classList.toggle("pear-unobtrusive-player", isEnabled("unobtrusive-player"));
    root.classList.toggle("pear-ambient-mode", isEnabled("ambient-mode"));
    root.classList.toggle("pear-album-theme", isEnabled("album-color-theme"));
    root.classList.toggle("pear-perf-mode", isEnabled("performance-improvement"));
    const vt = pCfg("video-toggle");
    root.classList.toggle("pear-hide-video", isEnabled("video-toggle") && Boolean(vt.hideVideo));
    if (!isEnabled("album-color-theme") && !isEnabled("ambient-mode")) {
      root.style.removeProperty("--pear-album-accent");
      root.style.removeProperty("--pear-album-glow");
      runtime.cachedAccent = "#7ae582";
    }
  }

  function syncClockTimer() {
    if (isEnabled("clock") && !document.hidden) {
      const el = document.getElementById("pear-clock-display");
      if (el) el.textContent = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
      if (!runtime.clockTimer) {
        runtime.clockTimer = setInterval(() => {
          if (document.hidden) return;
          const clockEl = document.getElementById("pear-clock-display");
          if (clockEl) clockEl.textContent = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
        }, 15000);
      }
    } else if (runtime.clockTimer) {
      clearInterval(runtime.clockTimer);
      runtime.clockTimer = null;
    }
  }

  function ensureNavbarControls() {
    if (!document.body) return;
    const navBar = document.querySelector("ytmusic-nav-bar .left-content, ytmusic-nav-bar");
    let container = document.getElementById("pear-nav-controls");
    const sig = `${isEnabled("navigation")}|${isEnabled("in-app-menu")}|${isEnabled("clock")}|${Boolean(navBar)}`;
    if (container && runtime.lastNavSig === sig) {
      if (navBar && container.parentElement !== navBar) {
        container.classList.remove("pear-floating-trigger");
        navBar.appendChild(container);
      }
      syncClockTimer();
      return;
    }
    runtime.lastNavSig = sig;

    if (!container) {
      container = document.createElement("div");
      container.id = "pear-nav-controls";
      container.className = "pear-nav-controls";
      if (navBar) {
        navBar.appendChild(container);
      } else {
        container.classList.add("pear-floating-trigger");
        document.body.appendChild(container);
      }
    } else if (navBar && container.parentElement !== navBar) {
      container.classList.remove("pear-floating-trigger");
      navBar.appendChild(container);
    }

    // Rebuild safely using DOM node removal (Trusted Types compliant)
    while (container.firstChild) container.removeChild(container.firstChild);

    if (isEnabled("navigation")) {
      const backBtn = document.createElement("button");
      backBtn.className = "pear-nav-btn";
      backBtn.title = "Back";
      backBtn.textContent = "←";
      backBtn.addEventListener("click", () => history.back());

      const fwdBtn = document.createElement("button");
      fwdBtn.className = "pear-nav-btn";
      fwdBtn.title = "Forward";
      fwdBtn.textContent = "→";
      fwdBtn.addEventListener("click", () => history.forward());

      container.appendChild(backBtn);
      container.appendChild(fwdBtn);
    }

    if (isEnabled("in-app-menu")) {
      const pearBtn = document.createElement("button");
      pearBtn.id = "pear-open-settings-btn";
      pearBtn.className = "pear-nav-btn pear-nav-btn--pear";
      pearBtn.title = "Pear Desktop Settings (Ctrl+,)";
      pearBtn.textContent = "🍐 Settings";
      pearBtn.addEventListener("click", () => {
        if (runtime.ctrl) runtime.ctrl.openSettings();
      });
      container.appendChild(pearBtn);
    }

    if (isEnabled("clock")) {
      const clockSpan = document.createElement("span");
      clockSpan.id = "pear-clock-display";
      clockSpan.className = "pear-clock";
      clockSpan.textContent = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
      container.appendChild(clockSpan);
    }
    syncClockTimer();
  }

  function ensurePlayerBarPills() {
    const rightControls = document.querySelector("ytmusic-player-bar .right-controls-buttons");
    if (!rightControls) return;
    const rate = isEnabled("playback-speed") ? Number(pCfg("playback-speed").playbackSpeed || 1.0) : 1.0;
    const pipOn = isEnabled("picture-in-picture") && Boolean(document.pictureInPictureEnabled);
    const sig = `${isEnabled("playback-speed")}:${rate}|${pipOn}|${isEnabled("synced-lyrics")}|${isEnabled("downloader")}`;
    let wrap = document.getElementById("pear-player-pills");
    if (wrap && wrap.parentElement === rightControls && runtime.lastPillsSig === sig) {
      return;
    }
    runtime.lastPillsSig = sig;
    if (!wrap) {
      wrap = document.createElement("div");
      wrap.id = "pear-player-pills";
      wrap.className = "pear-player-pills";
      rightControls.prepend(wrap);
    }
    while (wrap.firstChild) wrap.removeChild(wrap.firstChild);

    if (isEnabled("playback-speed")) {
      const cfg = pCfg("playback-speed");
      const rate = Number(cfg.playbackSpeed || 1.0);
      const speedBtn = document.createElement("button");
      speedBtn.className = "pear-pill-btn";
      speedBtn.textContent = rate.toFixed(2).replace(/\.00$/, "") + "x";
      speedBtn.title = "Cycle playback speed";
      speedBtn.addEventListener("click", () => {
        const steps = [0.75, 1.0, 1.25, 1.5, 2.0];
        const idx = steps.findIndex((s) => Math.abs(s - rate) < 0.05);
        const next = steps[(idx + 1) % steps.length];
        const v = document.querySelector("video");
        if (v) v.playbackRate = next;
        if (runtime.ctrl) {
          runtime.ctrl.postIpc({
            type: "updatePluginConfig",
            plugin_id: "playback-speed",
            patch: { playbackSpeed: next },
          });
        }
      });
      wrap.appendChild(speedBtn);
      const v = document.querySelector("video");
      if (v && Math.abs(v.playbackRate - rate) > 0.01) v.playbackRate = rate;
    } else {
      const v = document.querySelector("video");
      if (v && v.playbackRate !== 1.0) v.playbackRate = 1.0;
    }

    if (isEnabled("picture-in-picture") && document.pictureInPictureEnabled) {
      const pipBtn = document.createElement("button");
      pipBtn.className = "pear-pill-btn";
      pipBtn.textContent = "PiP";
      pipBtn.title = "Toggle Picture-in-Picture";
      pipBtn.addEventListener("click", () => {
        const v = document.querySelector("video");
        if (!v) return;
        if (document.pictureInPictureElement) document.exitPictureInPicture().catch(() => {});
        else if (v.requestPictureInPicture) v.requestPictureInPicture().catch(() => {});
      });
      wrap.appendChild(pipBtn);
    }

    if (isEnabled("synced-lyrics")) {
      const lyrBtn = document.createElement("button");
      lyrBtn.className = "pear-pill-btn";
      lyrBtn.textContent = "Lyrics";
      lyrBtn.addEventListener("click", () => {
        const panel = document.getElementById("pear-lyrics-panel");
        if (panel) {
          panel.classList.toggle("hidden");
          if (!panel.classList.contains("hidden")) {
            const v = document.querySelector("video");
            runtime.activeLyricIdx = -1;
            if (v) updateActiveLyric(v.currentTime || 0);
          }
        }
      });
      wrap.appendChild(lyrBtn);
    }

    if (isEnabled("downloader")) {
      const dlBtn = document.createElement("button");
      dlBtn.className = "pear-pill-btn";
      dlBtn.textContent = "↓ MP3";
      dlBtn.title = "Download current track with yt-dlp";
      dlBtn.addEventListener("click", () => {
        const st = runtime.ctrl && runtime.ctrl.getState ? runtime.ctrl.getState() : null;
        const song = st && st.currentSong;
        if (song && song.videoId && runtime.ctrl) {
          runtime.ctrl.showToast("Starting download: " + song.title, 2000);
          runtime.ctrl.postIpc({
            type: "downloadSong",
            video_id: song.videoId,
            title: song.title || "",
            artist: song.artist || "",
          });
        }
      });
      wrap.appendChild(dlBtn);
    }
  }

  function applyCustomOutputDevice(video) {
    if (!video || !isEnabled("custom-output-device")) return;
    const sinkId = pCfg("custom-output-device").sinkId;
    if (sinkId && typeof video.setSinkId === "function") {
      video.setSinkId(String(sinkId)).catch(() => {});
    }
  }

  function applyCaptionsSelector(video) {
    if (!video || !isEnabled("captions-selector") || !video.textTracks) return;
    const cfg = pCfg("captions-selector");
    const disable = Boolean(cfg.disableCaptions);
    const pref = String(cfg.language || "").toLowerCase();
    for (let i = 0; i < video.textTracks.length; i++) {
      const tr = video.textTracks[i];
      if (disable) {
        tr.mode = "disabled";
      } else if (pref && tr.language && tr.language.toLowerCase().startsWith(pref)) {
        tr.mode = "showing";
      }
    }
  }

  function applyQualityChanger() {
    if (!isEnabled("quality-changer")) return;
    const q = String(pCfg("quality-changer").quality || "hd1080");
    const player = document.getElementById("movie_player");
    if (player && typeof player.setPlaybackQualityRange === "function") {
      try {
        player.setPlaybackQualityRange(q, q);
      } catch (_) {}
    }
  }

  function ensureAlbumActions() {
    if (!isEnabled("album-actions")) {
      const old = document.getElementById("pear-album-actions-btn");
      if (old) old.remove();
      return;
    }
    const header = document.querySelector("ytmusic-detail-header-renderer #buttons, ytmusic-responsive-header-renderer .actions-container");
    if (!header || document.getElementById("pear-album-actions-btn")) return;
    const btn = document.createElement("button");
    btn.id = "pear-album-actions-btn";
    btn.className = "pear-nav-btn";
    btn.textContent = "🔀 Pear Shuffle";
    btn.addEventListener("click", () => {
      const shuf = header.querySelector("yt-button-renderer button[aria-label*='Shuffle'], yt-button-shape button");
      if (shuf) shuf.click();
    });
    header.appendChild(btn);
  }

  function setupPreciseVolumeWheel() {
    const enabled = isEnabled("precise-volume");
    const bar = document.querySelector("ytmusic-player-bar");
    if (!enabled || !bar) {
      if (runtime.wheelBar && runtime.wheelHandler) {
        runtime.wheelBar.removeEventListener("wheel", runtime.wheelHandler, { passive: false });
        runtime.wheelBar = null;
        runtime.wheelHandler = null;
      }
      return;
    }
    if (runtime.wheelBar === bar && runtime.wheelHandler) return;
    if (runtime.wheelBar && runtime.wheelHandler) {
      runtime.wheelBar.removeEventListener("wheel", runtime.wheelHandler, { passive: false });
    }
    const handler = (e) => {
      if (!isEnabled("precise-volume")) return;
      const v = document.querySelector("video");
      if (!v) return;
      e.preventDefault();
      const step = (Number(pCfg("precise-volume").steps || 2) / 100);
      const delta = e.deltaY < 0 ? step : -step;
      const next = Math.max(0, Math.min(1, v.volume + delta));
      v.volume = next;
      v.muted = next === 0;
      if (runtime.ctrl) runtime.ctrl.showToast("Volume: " + Math.round(next * 100) + "%", 900);
    };
    bar.addEventListener("wheel", handler, { passive: false });
    runtime.wheelBar = bar;
    runtime.wheelHandler = handler;
  }

  function renderSponsorBlockBar() {
    const progress = document.querySelector("#progress-bar");
    if (!progress) return;
    let bar = progress.querySelector(".pear-sb-bar");
    if (!isEnabled("sponsorblock") || !runtime.sbSegments.length) {
      if (bar) bar.remove();
      return;
    }
    const v = document.querySelector("video");
    const dur = (v && Number.isFinite(v.duration) && v.duration > 0) ? v.duration : 0;
    if (!dur) return;
    if (!bar) {
      bar = document.createElement("div");
      bar.className = "pear-sb-bar";
      progress.appendChild(bar);
    }
    while (bar.firstChild) bar.removeChild(bar.firstChild);
    for (const seg of runtime.sbSegments) {
      const el = document.createElement("div");
      el.className = "pear-sb-seg";
      const leftPct = Math.max(0, Math.min(100, (seg.start / dur) * 100));
      const widthPct = Math.max(0.5, Math.min(100 - leftPct, ((seg.end - seg.start) / dur) * 100));
      el.style.left = leftPct + "%";
      el.style.width = widthPct + "%";
      el.title = seg.category;
      bar.appendChild(el);
    }
  }

  function renderLyricsPanel() {
    if (!document.body) return;
    let panel = document.getElementById("pear-lyrics-panel");
    if (!isEnabled("synced-lyrics")) {
      if (panel) panel.remove();
      return;
    }
    if (!panel) {
      panel = document.createElement("div");
      panel.id = "pear-lyrics-panel";
      const header = document.createElement("div");
      header.className = "pear-lyrics-header";
      const title = document.createElement("span");
      title.textContent = "Synced Lyrics";
      const closeBtn = document.createElement("button");
      closeBtn.className = "pear-pill-btn";
      closeBtn.textContent = "×";
      closeBtn.addEventListener("click", () => panel.classList.add("hidden"));
      header.appendChild(title);
      header.appendChild(closeBtn);

      const body = document.createElement("div");
      body.id = "pear-lyrics-body";
      body.className = "pear-lyrics-body";
      panel.appendChild(header);
      panel.appendChild(body);
      document.body.appendChild(panel);
    }

    const body = document.getElementById("pear-lyrics-body");
    if (!body) return;
    while (body.firstChild) body.removeChild(body.firstChild);

    const data = runtime.lyricsData;
    if (!data) {
      const msg = document.createElement("div");
      msg.className = "pear-lyric-line";
      msg.textContent = "Waiting for track lyrics...";
      body.appendChild(msg);
      return;
    }
    if (data.synced && Array.isArray(data.lines) && data.lines.length) {
      const showCodes = Boolean(pCfg("synced-lyrics").showTimeCodes);
      data.lines.forEach((line, idx) => {
        const row = document.createElement("div");
        row.className = "pear-lyric-line";
        row.setAttribute("data-idx", String(idx));
        const mins = String(Math.floor(line.timeSecs / 60)).padStart(2, "0");
        const secs = String(Math.floor(line.timeSecs % 60)).padStart(2, "0");
        row.textContent = (showCodes ? `[${mins}:${secs}] ` : "") + (line.text || "♪");
        row.addEventListener("click", () => {
          if (runtime.ctrl) runtime.ctrl.seekTo(line.timeSecs);
        });
        body.appendChild(row);
      });
    } else if (data.plainLyrics) {
      const pre = document.createElement("div");
      pre.className = "pear-lyric-line";
      pre.textContent = data.plainLyrics;
      body.appendChild(pre);
    } else {
      const none = document.createElement("div");
      none.className = "pear-lyric-line";
      none.textContent = "No lyrics found for this track.";
      body.appendChild(none);
    }
  }

  function updateActiveLyric(elapsed) {
    if (document.hidden || !isEnabled("synced-lyrics") || !runtime.lyricsData || !runtime.lyricsData.synced) return;
    const panel = document.getElementById("pear-lyrics-panel");
    if (!panel || panel.classList.contains("hidden")) return;
    const lines = runtime.lyricsData.lines || [];
    let active = -1;
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].timeSecs <= elapsed + 0.15) active = i;
      else break;
    }
    if (active === runtime.activeLyricIdx) return;
    runtime.activeLyricIdx = active;
    const body = document.getElementById("pear-lyrics-body");
    if (!body) return;
    body.querySelectorAll(".pear-lyric-line").forEach((el, idx) => {
      const isAct = idx === active;
      el.classList.toggle("active", isAct);
      if (isAct && typeof el.scrollIntoView === "function") {
        el.scrollIntoView({ block: "center", behavior: "smooth" });
      }
    });
  }

  function updateVisualizerLoop() {
    if (runtime.vizRaf) {
      cancelAnimationFrame(runtime.vizRaf);
      runtime.vizRaf = 0;
    }
    let canvas = document.getElementById("pear-visualizer-canvas");
    const v = document.querySelector("video");
    if (!isEnabled("visualizer") || !runtime.analyserNode || !v || v.paused || document.hidden) {
      if (canvas) {
        if (!isEnabled("visualizer")) {
          canvas.remove();
        } else {
          const ctx = canvas.getContext("2d");
          if (ctx) ctx.clearRect(0, 0, canvas.width, canvas.height);
        }
      }
      return;
    }
    if (!canvas && document.body) {
      canvas = document.createElement("canvas");
      canvas.id = "pear-visualizer-canvas";
      canvas.width = 640;
      canvas.height = 64;
      document.body.appendChild(canvas);
    }
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    const bins = new Uint8Array(runtime.analyserNode.frequencyBinCount);

    function draw() {
      const curV = runtime.connectedVideo || document.querySelector("video");
      if (!isEnabled("visualizer") || document.hidden || !curV || curV.paused || !runtime.analyserNode) {
        runtime.vizRaf = 0;
        return;
      }
      runtime.analyserNode.getByteFrequencyData(bins);
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      const barW = canvas.width / bins.length;
      ctx.fillStyle = runtime.cachedAccent || "#7ae582";
      for (let i = 0; i < bins.length; i++) {
        const h = (bins[i] / 255) * canvas.height;
        ctx.fillRect(i * barW, canvas.height - h, Math.max(2, barW - 2), h);
      }
      runtime.vizRaf = requestAnimationFrame(draw);
    }
    runtime.vizRaf = requestAnimationFrame(draw);
  }

  function sampleAlbumColor(imageUrl) {
    if (document.hidden || !imageUrl || (!isEnabled("album-color-theme") && !isEnabled("ambient-mode"))) return;
    const seq = ++runtime.colorSeq;
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = function () {
      if (seq !== runtime.colorSeq || document.hidden) return;
      try {
        const c = document.createElement("canvas");
        c.width = 8;
        c.height = 8;
        const ctx = c.getContext("2d");
        ctx.drawImage(img, 0, 0, 8, 8);
        const data = ctx.getImageData(0, 0, 8, 8).data;
        let r = 0, g = 0, b = 0, count = 0;
        for (let i = 0; i < data.length; i += 4) {
          r += data[i];
          g += data[i + 1];
          b += data[i + 2];
          count++;
        }
        if (count > 0) {
          r = Math.round(r / count);
          g = Math.round(g / count);
          b = Math.round(b / count);
          const accent = `rgb(${r}, ${g}, ${b})`;
          runtime.cachedAccent = accent;
          document.documentElement.style.setProperty("--pear-album-accent", accent);
          document.documentElement.style.setProperty("--pear-album-glow", `rgba(${r}, ${g}, ${b}, 0.28)`);
        }
      } catch (_) {}
    };
    img.src = imageUrl;
  }

  window.__PEAR_PLUGINS__ = {
    init(config, ctrl) {
      runtime.config = config || runtime.config;
      runtime.ctrl = ctrl;
      this.applyConfig(runtime.config);
    },
    applyConfig(config) {
      runtime.config = config || runtime.config;
      applyCssPluginClasses();
      ensureNavbarControls();
      ensurePlayerBarPills();
      setupPreciseVolumeWheel();
      renderLyricsPanel();
      renderSponsorBlockBar();
      ensureAlbumActions();
      applyQualityChanger();
      if (!isEnabled("crossfade") && runtime.crossfadeTimer) {
        clearInterval(runtime.crossfadeTimer);
        runtime.crossfadeTimer = null;
        runtime.userTargetVolume = null;
      }
      const v = document.querySelector("video");
      if (v) {
        ensureAudioGraph(v);
        applyCustomOutputDevice(v);
        applyCaptionsSelector(v);
        if (!isEnabled("skip-silences") && runtime.silenceSkipping) {
          runtime.silenceSkipping = false;
          runtime.silenceSinceMs = 0;
          v.playbackRate = isEnabled("playback-speed") ? Number(pCfg("playback-speed").playbackSpeed || 1.0) : 1.0;
        }
      }
      updateVisualizerLoop();
    },
    ensureUiAttached() {
      if (!document.getElementById("pear-nav-controls")) ensureNavbarControls();
      if (!document.getElementById("pear-player-pills")) ensurePlayerBarPills();
      ensureAlbumActions();
      setupPreciseVolumeWheel();
    },
    onVideoAttached(video) {
      if (isEnabled("disable-autoplay") && !runtime.coldStartPaused) {
        runtime.coldStartPaused = true;
        setTimeout(() => video.pause(), 50);
      }
      if (isEnabled("playback-speed")) {
        video.playbackRate = Number(pCfg("playback-speed").playbackSpeed || 1.0);
      }
      ensureAudioGraph(video);
      applyCustomOutputDevice(video);
      applyCaptionsSelector(video);
      applyQualityChanger();
      updateVisualizerLoop();
    },
    onPlaybackChanged(isPlaying, video) {
      if (isPlaying && video) {
        ensureAudioGraph(video);
      } else if (!isPlaying && runtime.audioCtx && runtime.audioCtx.state === "running") {
        runtime.audioCtx.suspend().catch(() => {});
      }
      updateVisualizerLoop();
    },
    onVisibilityChanged(hidden) {
      syncClockTimer();
      updateVisualizerLoop();
      if (!hidden) {
        const st = runtime.ctrl && runtime.ctrl.getState ? runtime.ctrl.getState() : null;
        if (st && st.currentSong && st.currentSong.imageSrc) {
          sampleAlbumColor(st.currentSong.imageSrc);
        }
        const v = document.querySelector("video");
        if (v) {
          runtime.activeLyricIdx = -1;
          updateActiveLyric(v.currentTime || 0);
        }
      }
    },
    setEqualizerBandsLive(bands) {
      if (!Array.isArray(runtime.eqFilters) || !Array.isArray(bands)) return;
      runtime.eqFilters.forEach((filter, i) => {
        filter.gain.value = isEnabled("equalizer") ? Number(bands[i] || 0) : 0;
      });
    },
    onSongChanged(song) {
      runtime.currentVideoId = (song && song.videoId) || "";
      runtime.sbSegments = [];
      runtime.sbVideoId = "";
      runtime.lastSkippedKey = "";
      runtime.lyricsData = null;
      runtime.activeLyricIdx = -1;
      runtime.silenceSinceMs = 0;
      renderLyricsPanel();
      if (song && song.imageSrc) sampleAlbumColor(song.imageSrc);
      renderSponsorBlockBar();
      if (isEnabled("crossfade")) {
        const v = document.querySelector("video");
        if (v) {
          clearInterval(runtime.crossfadeTimer);
          const targetVol = runtime.userTargetVolume !== null ? runtime.userTargetVolume : (v.volume > 0.05 ? v.volume : 1.0);
          runtime.userTargetVolume = targetVol;
          v.volume = Math.min(0.05, targetVol);
          runtime.crossfadeTimer = setInterval(() => {
            if (!isEnabled("crossfade") || !v.isConnected) {
              clearInterval(runtime.crossfadeTimer);
              runtime.crossfadeTimer = null;
              runtime.userTargetVolume = null;
              return;
            }
            if (v.volume >= targetVol - 0.03) {
              v.volume = targetVol;
              runtime.userTargetVolume = null;
              clearInterval(runtime.crossfadeTimer);
              runtime.crossfadeTimer = null;
            } else {
              v.volume = Math.min(targetVol, v.volume + 0.06);
            }
          }, 80);
        }
      }
    },
    onTimeUpdate(elapsed, video) {
      // SponsorBlock segment skipping
      if (isEnabled("sponsorblock") && runtime.sbSegments.length && video) {
        for (const seg of runtime.sbSegments) {
          if (elapsed >= seg.start && elapsed < seg.end - 0.35) {
            const key = `${runtime.sbVideoId}:${seg.start}`;
            if (runtime.lastSkippedKey !== key) {
              runtime.lastSkippedKey = key;
              video.currentTime = seg.end;
              if (runtime.ctrl) runtime.ctrl.showToast("Skipped " + seg.category + " segment", 1800);
            }
            break;
          }
        }
      }
      // Skip silences (full fftSize buffer + 350ms continuous silence threshold)
      if (isEnabled("skip-silences") && runtime.analyserNode && video && !video.paused) {
        if (!runtime.silenceBuf || runtime.silenceBuf.length !== runtime.analyserNode.fftSize) {
          runtime.silenceBuf = new Uint8Array(runtime.analyserNode.fftSize);
        }
        const buf = runtime.silenceBuf;
        runtime.analyserNode.getByteTimeDomainData(buf);
        let maxDev = 0;
        for (let i = 0; i < buf.length; i++) {
          const d = Math.abs(buf[i] - 128);
          if (d > maxDev) maxDev = d;
        }
        const now = performance.now();
        const baseRate = isEnabled("playback-speed") ? Number(pCfg("playback-speed").playbackSpeed || 1.0) : 1.0;
        if (maxDev < 2) {
          if (!runtime.silenceSinceMs) runtime.silenceSinceMs = now;
          if (now - runtime.silenceSinceMs >= 350) {
            runtime.silenceSkipping = true;
            video.playbackRate = 2.5;
          }
        } else {
          runtime.silenceSinceMs = 0;
          if (runtime.silenceSkipping) {
            runtime.silenceSkipping = false;
            video.playbackRate = baseRate;
          }
        }
      } else if (runtime.silenceSkipping && video) {
        runtime.silenceSkipping = false;
        runtime.silenceSinceMs = 0;
        video.playbackRate = isEnabled("playback-speed") ? Number(pCfg("playback-speed").playbackSpeed || 1.0) : 1.0;
      }
      // Synced lyrics highlight
      updateActiveLyric(elapsed);
    },
    onLikeStateChanged(likeState) {
      if (isEnabled("skip-disliked-songs") && likeState === "DISLIKE" && runtime.ctrl) {
        runtime.ctrl.showToast("Skipping disliked song", 1500);
        setTimeout(() => runtime.ctrl.next(), 200);
      }
    },
    onSponsorBlockSegments(videoId, segments) {
      if (runtime.currentVideoId && videoId && videoId !== runtime.currentVideoId) return;
      runtime.sbVideoId = videoId || "";
      runtime.sbSegments = Array.isArray(segments) ? segments : [];
      renderSponsorBlockBar();
    },
    onLyricsResult(result) {
      if (runtime.currentVideoId && result && result.videoId && result.videoId !== runtime.currentVideoId) return;
      runtime.lyricsData = result;
      runtime.activeLyricIdx = -1;
      renderLyricsPanel();
    },
    applyVolumeCurve(linear) {
      if (!isEnabled("exponential-volume")) return linear;
      return Math.pow(Math.max(0, Math.min(1, linear)), 2.2);
    },
  };
})();
