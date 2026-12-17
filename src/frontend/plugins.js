// Pear Desktop Rust - Renderer Plugins (Trusted-Types-Safe, Lazy AudioContext)
(function () {
  if (window.__PEAR_PLUGINS__) return;

  const EQ_FREQS = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

  const EQ_PRESETS = {
    Flat: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    "Bass Boost": [6, 5, 4, 2, 0, 0, 0, 1, 2, 2],
    Vocal: [-2, -1, 0, 2, 4, 4, 3, 1, 0, -1],
    Rock: [4, 3, 1, 0, -1, 0, 2, 3, 4, 4],
    Electronic: [5, 4, 2, 0, -1, 1, 2, 4, 5, 5],
    "Late Night": [3, 2, 1, 0, 1, 1, 0, -1, -2, -3],
  };
  window.__PEAR_EQ_PRESETS__ = EQ_PRESETS;
  window.__PEAR_PLUGINS_EXT__ = window.__PEAR_PLUGINS_EXT__ || [];

  const sourceNodeCache = new WeakMap();

  const runtime = {
    config: { options: {}, plugins: {} },
    ctrl: null,
    audioCtx: null,
    sourceNode: null,
    preampNode: null,
    eqFilters: [],
    compressorNode: null,
    normGainNode: null,
    limiterNode: null,
    analyserNode: null,
    connectedVideo: null,
    sbSegments: [],
    sbVideoId: "",
    currentVideoId: "",
    dislikedSkippedId: "",
    lastSkippedKey: "",
    skippedUndoKeys: new Set(),
    lyricsData: null,
    activeLyricIdx: -1,
    clockTimer: null,
    vizRaf: 0,
    coldStartPaused: false,
    crossfadeTimer: null,
    fadingOutActive: false,
    settingCrossfadeVol: false,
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
    activeDownloads: {},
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
      isEnabled("loudness-normalization") ||
      isEnabled("skip-silences") ||
      isEnabled("visualizer")
    );
  }

  function resetAudioProcessingNodes() {
    if (runtime.preampNode) {
      runtime.preampNode.gain.value = 1;
    }
    if (Array.isArray(runtime.eqFilters)) {
      runtime.eqFilters.forEach((filter) => {
        filter.gain.value = 0;
      });
    }
    if (runtime.compressorNode) {
      runtime.compressorNode.threshold.value = 0;
      runtime.compressorNode.ratio.value = 1;
    }
    if (runtime.normGainNode) {
      runtime.normGainNode.gain.value = 1;
    }
  }

  function disconnectAudioNodes() {
    if (runtime.sourceNode) {
      try { runtime.sourceNode.disconnect(); } catch (_) {}
    }
    if (runtime.preampNode) {
      try { runtime.preampNode.disconnect(); } catch (_) {}
    }
    if (Array.isArray(runtime.eqFilters)) {
      runtime.eqFilters.forEach((f) => {
        try { f.disconnect(); } catch (_) {}
      });
    }
    if (runtime.compressorNode) {
      try { runtime.compressorNode.disconnect(); } catch (_) {}
    }
    if (runtime.normGainNode) {
      try { runtime.normGainNode.disconnect(); } catch (_) {}
    }
    if (runtime.limiterNode) {
      try { runtime.limiterNode.disconnect(); } catch (_) {}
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

      if (!runtime.preampNode) {
        runtime.preampNode = runtime.audioCtx.createGain();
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
      if (!runtime.normGainNode) {
        runtime.normGainNode = runtime.audioCtx.createGain();
      }
      if (!runtime.limiterNode) {
        runtime.limiterNode = runtime.audioCtx.createDynamicsCompressor();
        runtime.limiterNode.threshold.value = -1.0;
        runtime.limiterNode.knee.value = 0.0;
        runtime.limiterNode.ratio.value = 20.0;
        runtime.limiterNode.attack.value = 0.002;
        runtime.limiterNode.release.value = 0.1;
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
        prev.connect(runtime.preampNode);
        prev = runtime.preampNode;
        for (const f of runtime.eqFilters) {
          prev.connect(f);
          prev = f;
        }
      }
      if (isEnabled("audio-compressor")) {
        prev.connect(runtime.compressorNode);
        prev = runtime.compressorNode;
      }
      if (isEnabled("loudness-normalization")) {
        prev.connect(runtime.normGainNode);
        prev = runtime.normGainNode;
        prev.connect(runtime.limiterNode);
        prev = runtime.limiterNode;
      } else if (runtime.normGainNode) {
        runtime.normGainNode.gain.value = 1;
      }
      if (isEnabled("visualizer") || isEnabled("skip-silences") || isEnabled("loudness-normalization")) {
        prev.connect(runtime.analyserNode);
        prev = runtime.analyserNode;
      }
      prev.connect(runtime.audioCtx.destination);

      // Apply Equalizer gains & preamp
      const eq = pCfg("equalizer");
      const bands = Array.isArray(eq.bands) ? eq.bands : [];
      const preampDb = Number(eq.preampDb || 0);
      if (runtime.preampNode) {
        runtime.preampNode.gain.value = isEnabled("equalizer") ? Math.pow(10, Math.max(-12, Math.min(12, preampDb)) / 20) : 1;
      }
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
    const dlCfg = pCfg("downloader");
    const dlFmt = String(dlCfg.format || "mp3").toUpperCase();
    const curDl = runtime.currentVideoId ? runtime.activeDownloads[runtime.currentVideoId] : null;
    const dlSig = curDl ? `${curDl.status}:${Math.round(curDl.percent || 0)}` : dlFmt;
    const vtHide = isEnabled("video-toggle") && Boolean(pCfg("video-toggle").hideVideo);
    const extSig = window.__PEAR_PLUGINS_EXT__.map((ext) => (ext.pillSig ? ext.pillSig() : "")).join("|");
    const sig = `${isEnabled("playback-speed")}:${rate}|${pipOn}|${isEnabled("synced-lyrics")}|${isEnabled("downloader")}:${dlSig}|${isEnabled("video-toggle")}:${vtHide}|${extSig}`;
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
    const vidEl = document.querySelector("video");
    if (vidEl) {
      const varispeed = isEnabled("playback-speed") && Boolean(pCfg("playback-speed").varispeed);
      vidEl.preservesPitch = !varispeed;
      vidEl.webkitPreservesPitch = !varispeed;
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

    if (isEnabled("video-toggle")) {
      const vt = pCfg("video-toggle");
      const hidden = Boolean(vt.hideVideo);
      const vtBtn = document.createElement("button");
      vtBtn.className = "pear-pill-btn";
      vtBtn.textContent = hidden ? "Audio" : "Video";
      vtBtn.title = hidden ? "Switch to Video mode" : "Switch to Audio-only mode";
      vtBtn.addEventListener("click", () => {
        const nextHidden = !Boolean(pCfg("video-toggle").hideVideo);
        if (vt.forceSongMode !== false) {
          const avToggle = document.querySelector("ytmusic-av-toggle");
          if (avToggle) {
            const buttons = avToggle.querySelectorAll("button, .song-button, .video-button");
            const idx = nextHidden ? 0 : 1;
            if (buttons[idx] && typeof buttons[idx].click === "function") {
              buttons[idx].click();
            }
          }
        }
        if (vt.reduceQualityWhenHidden !== false) {
          const player = document.getElementById("movie_player");
          if (player && typeof player.setPlaybackQualityRange === "function") {
            try {
              const targetQ = nextHidden ? "small" : String(pCfg("quality-changer").quality || "hd1080");
              player.setPlaybackQualityRange(targetQ, targetQ);
            } catch (_) {}
          }
        }
        if (runtime.ctrl) {
          runtime.ctrl.postIpc({
            type: "updatePluginConfig",
            plugin_id: "video-toggle",
            patch: { hideVideo: nextHidden },
          });
        }
      });
      wrap.appendChild(vtBtn);
    }

    if (isEnabled("downloader")) {
      const fmt = String(pCfg("downloader").format || "mp3").toUpperCase();
      const active = runtime.currentVideoId ? runtime.activeDownloads[runtime.currentVideoId] : null;
      const dlBtn = document.createElement("button");
      dlBtn.className = "pear-pill-btn";
      if (active && active.status !== "done" && active.status !== "error") {
        dlBtn.textContent = active.status === "converting" ? "Converting..." : "↓ " + Math.round(active.percent || 0) + "%";
        dlBtn.title = "Click to cancel download";
        dlBtn.addEventListener("click", () => {
          if (runtime.ctrl && runtime.currentVideoId) {
            runtime.ctrl.postIpc({ type: "cancelDownload", video_id: runtime.currentVideoId });
          }
        });
      } else {
        dlBtn.textContent = "↓ " + fmt;
        dlBtn.title = "Download current track (" + fmt + ") with yt-dlp";
        dlBtn.addEventListener("click", () => {
          const st = runtime.ctrl && runtime.ctrl.getState ? runtime.ctrl.getState() : null;
          const song = st && st.currentSong;
          if (song && song.videoId && runtime.ctrl) {
            runtime.activeDownloads[song.videoId] = { percent: 0, status: "starting" };
            runtime.lastPillsSig = "";
            ensurePlayerBarPills();
            if (typeof runtime.ctrl.showActionToast === "function") {
              runtime.ctrl.showActionToast(
                "Downloading: " + song.title,
                "Cancel",
                () => runtime.ctrl.postIpc({ type: "cancelDownload", video_id: song.videoId }),
                5000
              );
            } else {
              runtime.ctrl.showToast("Starting download: " + song.title, 2000);
            }
            runtime.ctrl.postIpc({
              type: "downloadSong",
              video_id: song.videoId,
              title: song.title || "",
              artist: song.artist || "",
            });
          }
        });
      }
      wrap.appendChild(dlBtn);
    }

    for (const ext of window.__PEAR_PLUGINS_EXT__) {
      if (typeof ext.onPlayerBarPills === "function") {
        ext.onPlayerBarPills(wrap, rightControls);
      }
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
      el.setAttribute("data-category", seg.category || "sponsor");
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
      if (pCfg("synced-lyrics").docked) {
        panel.classList.add("docked");
      }
      const header = document.createElement("div");
      header.className = "pear-lyrics-header";
      const title = document.createElement("span");
      title.textContent = "Synced Lyrics";

      const controls = document.createElement("div");
      controls.className = "pear-lyrics-controls";

      const updateOffset = (delta) => {
        const cur = Number(pCfg("synced-lyrics").timingOffset || 0);
        const next = delta === null ? 0 : Math.round((cur + delta) * 100) / 100;
        if (runtime.config.plugins["synced-lyrics"]) {
          runtime.config.plugins["synced-lyrics"].timingOffset = next;
        }
        if (runtime.ctrl) {
          runtime.ctrl.postIpc({
            type: "updatePluginConfig",
            plugin_id: "synced-lyrics",
            patch: { timingOffset: next },
          });
        }
        const readEl = document.getElementById("pear-lyrics-offset-val");
        if (readEl) readEl.textContent = (next >= 0 ? "+" : "") + next.toFixed(2) + "s";
        const v = document.querySelector("video");
        runtime.activeLyricIdx = -1;
        if (v) updateActiveLyric(v.currentTime || 0);
      };

      const minusBtn = document.createElement("button");
      minusBtn.type = "button";
      minusBtn.className = "pear-pill-btn";
      minusBtn.textContent = "-0.25s";
      minusBtn.title = "Shift lyrics earlier by 0.25s";
      minusBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        updateOffset(-0.25);
      });

      const offsetVal = document.createElement("button");
      offsetVal.type = "button";
      offsetVal.id = "pear-lyrics-offset-val";
      offsetVal.className = "pear-pill-btn";
      const initOff = Number(pCfg("synced-lyrics").timingOffset || 0);
      offsetVal.textContent = (initOff >= 0 ? "+" : "") + initOff.toFixed(2) + "s";
      offsetVal.title = "Click to reset timing offset";
      offsetVal.addEventListener("click", (e) => {
        e.stopPropagation();
        updateOffset(null);
      });

      const plusBtn = document.createElement("button");
      plusBtn.type = "button";
      plusBtn.className = "pear-pill-btn";
      plusBtn.textContent = "+0.25s";
      plusBtn.title = "Shift lyrics later by 0.25s";
      plusBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        updateOffset(0.25);
      });

      const dockBtn = document.createElement("button");
      dockBtn.type = "button";
      dockBtn.className = "pear-pill-btn";
      dockBtn.textContent = pCfg("synced-lyrics").docked ? "Float" : "Dock";
      dockBtn.title = "Toggle docked or floating lyrics panel";
      dockBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        const nextDocked = !panel.classList.contains("docked");
        panel.classList.toggle("docked", nextDocked);
        if (nextDocked) {
          panel.style.left = "";
          panel.style.top = "";
          panel.style.right = "";
          panel.style.bottom = "";
        }
        dockBtn.textContent = nextDocked ? "Float" : "Dock";
        if (runtime.ctrl) {
          runtime.ctrl.postIpc({
            type: "updatePluginConfig",
            plugin_id: "synced-lyrics",
            patch: { docked: nextDocked },
          });
        }
      });

      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "pear-pill-btn";
      closeBtn.setAttribute("aria-label", "Close lyrics panel");
      closeBtn.textContent = "×";
      closeBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        panel.classList.add("hidden");
      });

      controls.appendChild(minusBtn);
      controls.appendChild(offsetVal);
      controls.appendChild(plusBtn);
      controls.appendChild(dockBtn);
      controls.appendChild(closeBtn);
      header.appendChild(title);
      header.appendChild(controls);

      // Drag support when floating
      let dragging = false;
      let startX = 0;
      let startY = 0;
      let origLeft = 0;
      let origTop = 0;
      header.addEventListener("mousedown", (e) => {
        if (panel.classList.contains("docked") || e.target.closest("button")) return;
        dragging = true;
        const rect = panel.getBoundingClientRect();
        startX = e.clientX;
        startY = e.clientY;
        origLeft = rect.left;
        origTop = rect.top;
        panel.style.right = "auto";
        panel.style.bottom = "auto";
        panel.style.left = origLeft + "px";
        panel.style.top = origTop + "px";
        e.preventDefault();
      });
      window.addEventListener("mousemove", (e) => {
        if (!dragging) return;
        const maxLeft = Math.max(8, window.innerWidth - panel.offsetWidth - 8);
        const maxTop = Math.max(8, window.innerHeight - panel.offsetHeight - 8);
        panel.style.left = Math.max(8, Math.min(maxLeft, origLeft + (e.clientX - startX))) + "px";
        panel.style.top = Math.max(8, Math.min(maxTop, origTop + (e.clientY - startY))) + "px";
      });
      window.addEventListener("mouseup", () => {
        dragging = false;
      });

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
          const off = Number(pCfg("synced-lyrics").timingOffset || 0);
          if (runtime.ctrl) runtime.ctrl.seekTo(Math.max(0, line.timeSecs - off));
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
    const offset = Number(pCfg("synced-lyrics").timingOffset || 0);
    const adjusted = elapsed + offset;
    const lines = runtime.lyricsData.lines || [];
    let active = -1;
    for (let i = 0; i < lines.length; i++) {
      if (lines[i].timeSecs <= adjusted + 0.15) active = i;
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

  function normalizeAccelEvent(e) {
    const parts = [];
    if (e.ctrlKey) parts.push("ctrl");
    if (e.shiftKey) parts.push("shift");
    if (e.altKey) parts.push("alt");
    if (e.metaKey) parts.push("super");
    let k = (e.key || "").toLowerCase();
    if (k === " ") k = "space";
    else if (k === "arrowleft") k = "left";
    else if (k === "arrowright") k = "right";
    else if (k === "arrowup") k = "up";
    else if (k === "arrowdown") k = "down";
    if (!["control", "shift", "alt", "meta"].includes(k)) {
      parts.push(k);
    }
    return parts.join("+");
  }

  function normalizeAccelSpec(spec) {
    if (!spec || typeof spec !== "string") return "";
    return spec
      .split("+")
      .map((s) => s.trim().toLowerCase())
      .map((t) => {
        if (t === "control" || t === "commandorcontrol" || t === "cmdorctrl") return "ctrl";
        if (t === "option") return "alt";
        if (t === "meta" || t === "cmd" || t === "command" || t === "win") return "super";
        if (t === "arrowleft") return "left";
        if (t === "arrowright") return "right";
        if (t === "arrowup") return "up";
        if (t === "arrowdown") return "down";
        return t;
      })
      .filter(Boolean)
      .join("+");
  }

  function setupLocalShortcutsListener() {
    if (window.__PEAR_LOCAL_SHORTCUTS_BOUND__) return;
    window.__PEAR_LOCAL_SHORTCUTS_BOUND__ = true;
    document.addEventListener("keydown", (e) => {
      if (!isEnabled("shortcuts") || !runtime.ctrl) return;
      const tag = e.target && e.target.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || (e.target && e.target.isContentEditable)) {
        return;
      }
      const settingsOverlay = document.getElementById("pear-settings-overlay");
      if (settingsOverlay && !settingsOverlay.classList.contains("hidden")) return;
      const cmdOverlay = document.getElementById("pear-cmd-palette");
      if (cmdOverlay && !cmdOverlay.classList.contains("hidden")) return;

      const local = pCfg("shortcuts").local || {};
      const pressed = normalizeAccelEvent(e);
      if (!pressed) return;
      if (local.previous && pressed === normalizeAccelSpec(local.previous)) {
        e.preventDefault();
        runtime.ctrl.previous();
      } else if (local.playPause && pressed === normalizeAccelSpec(local.playPause)) {
        e.preventDefault();
        runtime.ctrl.togglePlay();
      } else if (local.next && pressed === normalizeAccelSpec(local.next)) {
        e.preventDefault();
        runtime.ctrl.next();
      }
    });
  }

  window.__PEAR_PLUGINS__ = {
    init(config, ctrl) {
      runtime.config = config || runtime.config;
      runtime.ctrl = ctrl;
      setupLocalShortcutsListener();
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
        runtime.fadingOutActive = false;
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
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onConfig === "function") ext.onConfig(runtime.config, runtime.ctrl, runtime);
      }
    },
    ensureUiAttached() {
      if (!document.getElementById("pear-nav-controls")) ensureNavbarControls();
      if (!document.getElementById("pear-player-pills")) ensurePlayerBarPills();
      ensureAlbumActions();
      setupPreciseVolumeWheel();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onEnsureUi === "function") ext.onEnsureUi(runtime.config, runtime.ctrl, runtime);
      }
    },
    onVideoAttached(video) {
      if (isEnabled("disable-autoplay") && !runtime.coldStartPaused) {
        runtime.coldStartPaused = true;
        setTimeout(() => video.pause(), 50);
      }
      if (isEnabled("playback-speed")) {
        video.playbackRate = Number(pCfg("playback-speed").playbackSpeed || 1.0);
        const varispeed = Boolean(pCfg("playback-speed").varispeed);
        video.preservesPitch = !varispeed;
        video.webkitPreservesPitch = !varispeed;
      } else {
        video.preservesPitch = true;
        video.webkitPreservesPitch = true;
      }
      if (video && !video.__pearVolCancelBound) {
        video.__pearVolCancelBound = true;
        video.addEventListener("volumechange", () => {
          if (runtime.settingCrossfadeVol) return;
          if (runtime.crossfadeTimer) {
            clearInterval(runtime.crossfadeTimer);
            runtime.crossfadeTimer = null;
            runtime.userTargetVolume = null;
          }
          if (runtime.fadingOutActive) {
            runtime.userTargetVolume = video.volume;
          }
        });
      }
      ensureAudioGraph(video);
      applyCustomOutputDevice(video);
      applyCaptionsSelector(video);
      applyQualityChanger();
      updateVisualizerLoop();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onVideoAttached === "function") ext.onVideoAttached(video, runtime.config, runtime.ctrl);
      }
    },
    onPlaybackChanged(isPlaying, video) {
      if (isPlaying && video) {
        ensureAudioGraph(video);
      } else if (!isPlaying && runtime.audioCtx && runtime.audioCtx.state === "running") {
        runtime.audioCtx.suspend().catch(() => {});
      }
      updateVisualizerLoop();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onPlaybackChanged === "function") ext.onPlaybackChanged(isPlaying, video);
      }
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
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onVisibilityChanged === "function") ext.onVisibilityChanged(hidden);
      }
    },
    setEqualizerBandsLive(bands) {
      this.setEqualizerLive(bands, Number(pCfg("equalizer").preampDb || 0));
    },
    setEqualizerLive(bands, preampDb) {
      if (runtime.preampNode && typeof preampDb === "number") {
        runtime.preampNode.gain.value = isEnabled("equalizer")
          ? Math.pow(10, Math.max(-12, Math.min(12, preampDb)) / 20)
          : 1;
      }
      if (!Array.isArray(runtime.eqFilters) || !Array.isArray(bands)) return;
      runtime.eqFilters.forEach((filter, i) => {
        filter.gain.value = isEnabled("equalizer") ? Number(bands[i] || 0) : 0;
      });
    },
    getAudioNodes() {
      return {
        audioCtx: runtime.audioCtx,
        analyserNode: runtime.analyserNode,
        normGainNode: runtime.normGainNode,
        eqFilters: runtime.eqFilters,
        preampNode: runtime.preampNode,
      };
    },
    getRuntime() {
      return runtime;
    },
    onDownloadProgress(videoId, title, percent, status) {
      if (!videoId) return;
      if (status === "done" || status === "error") {
        delete runtime.activeDownloads[videoId];
      } else {
        runtime.activeDownloads[videoId] = { title, percent, status };
      }
      ensurePlayerBarPills();
    },
    onRuntimeStatus(st) {
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onRuntimeStatus === "function") ext.onRuntimeStatus(st);
      }
    },
    onMiniPlayerChanged(enabled) {
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onMiniPlayerChanged === "function") ext.onMiniPlayerChanged(enabled);
      }
    },
    onSongChanged(song) {
      runtime.currentVideoId = (song && song.videoId) || "";
      runtime.dislikedSkippedId = "";
      runtime.sbSegments = [];
      runtime.sbVideoId = "";
      runtime.lastSkippedKey = "";
      runtime.skippedUndoKeys.clear();
      runtime.lyricsData = null;
      runtime.activeLyricIdx = -1;
      runtime.silenceSinceMs = 0;
      runtime.fadingOutActive = false;
      renderLyricsPanel();
      if (song && song.imageSrc) sampleAlbumColor(song.imageSrc);
      renderSponsorBlockBar();
      ensurePlayerBarPills();
      if (isEnabled("crossfade")) {
        const v = document.querySelector("video");
        const fadeInMs = Math.max(200, Math.min(8000, Number(pCfg("crossfade").fadeInMs || 1500)));
        if (v) {
          clearInterval(runtime.crossfadeTimer);
          const targetVol = runtime.userTargetVolume !== null ? runtime.userTargetVolume : (v.volume > 0.05 ? v.volume : 1.0);
          runtime.userTargetVolume = targetVol;
          const tickMs = 60;
          const steps = Math.max(1, Math.round(fadeInMs / tickMs));
          const stepInc = (targetVol - 0.05) / steps;
          runtime.settingCrossfadeVol = true;
          v.volume = Math.min(0.05, targetVol);
          runtime.settingCrossfadeVol = false;
          runtime.crossfadeTimer = setInterval(() => {
            if (!isEnabled("crossfade") || !v.isConnected) {
              clearInterval(runtime.crossfadeTimer);
              runtime.crossfadeTimer = null;
              runtime.userTargetVolume = null;
              return;
            }
            runtime.settingCrossfadeVol = true;
            if (v.volume >= targetVol - 0.02) {
              v.volume = targetVol;
              runtime.settingCrossfadeVol = false;
              runtime.userTargetVolume = null;
              clearInterval(runtime.crossfadeTimer);
              runtime.crossfadeTimer = null;
            } else {
              v.volume = Math.min(targetVol, v.volume + Math.max(0.01, stepInc));
              runtime.settingCrossfadeVol = false;
            }
          }, tickMs);
        }
      }
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onSongChanged === "function") ext.onSongChanged(song, runtime.config, runtime.ctrl);
      }
    },
    onTimeUpdate(elapsed, video) {
      // Crossfade fade-out near end of track
      if (isEnabled("crossfade") && video && Number.isFinite(video.duration) && video.duration > 10) {
        const fadeOutSecs = Math.max(0, Math.min(8, Number(pCfg("crossfade").fadeOutMs || 1500) / 1000));
        const remaining = video.duration - elapsed;
        if (fadeOutSecs > 0.2 && remaining > 0 && remaining <= fadeOutSecs && !runtime.crossfadeTimer) {
          if (!runtime.fadingOutActive) {
            runtime.fadingOutActive = true;
            if (runtime.userTargetVolume === null) {
              runtime.userTargetVolume = video.volume > 0.05 ? video.volume : 1.0;
            }
          }
          const ratio = Math.max(0.05, Math.min(1, remaining / fadeOutSecs));
          runtime.settingCrossfadeVol = true;
          video.volume = Math.max(0.03, runtime.userTargetVolume * ratio);
          runtime.settingCrossfadeVol = false;
        } else if (runtime.fadingOutActive && remaining > fadeOutSecs + 0.5) {
          runtime.fadingOutActive = false;
          if (runtime.userTargetVolume !== null) {
            runtime.settingCrossfadeVol = true;
            video.volume = runtime.userTargetVolume;
            runtime.settingCrossfadeVol = false;
            runtime.userTargetVolume = null;
          }
        }
      }

      // SponsorBlock segment skipping
      const sbCfg = pCfg("sponsorblock");
      if (isEnabled("sponsorblock") && sbCfg.autoSkip !== false && runtime.sbSegments.length && video) {
        for (const seg of runtime.sbSegments) {
          if (elapsed >= seg.start && elapsed < seg.end - 0.35) {
            const key = `${runtime.sbVideoId}:${seg.start}`;
            if (runtime.lastSkippedKey !== key && !runtime.skippedUndoKeys.has(key)) {
              runtime.lastSkippedKey = key;
              video.currentTime = seg.end;
              if (runtime.ctrl && sbCfg.showSkipToast !== false) {
                if (typeof runtime.ctrl.showActionToast === "function") {
                  runtime.ctrl.showActionToast(
                    "Skipped " + seg.category + " segment",
                    "Undo",
                    () => {
                      runtime.skippedUndoKeys.add(key);
                      const vNow = document.querySelector("video");
                      if (vNow) vNow.currentTime = seg.start;
                    },
                    3500
                  );
                } else {
                  runtime.ctrl.showToast("Skipped " + seg.category + " segment", 1800);
                }
              }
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

      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onTimeUpdate === "function") ext.onTimeUpdate(elapsed, video, runtime.config, runtime.ctrl);
      }
    },
    onLikeStateChanged(likeState) {
      if (isEnabled("skip-disliked-songs") && likeState === "DISLIKE" && runtime.ctrl) {
        const vid = runtime.currentVideoId || "";
        if (vid && runtime.dislikedSkippedId === vid) return;
        runtime.dislikedSkippedId = vid;
        runtime.ctrl.showToast("Skipping disliked song", 1500);
        setTimeout(() => {
          if (!vid || runtime.currentVideoId === vid) {
            runtime.ctrl.next();
          }
        }, 250);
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
      const hasLrc = result && ((result.synced && Array.isArray(result.lines) && result.lines.length) || result.plainLyrics);
      if (!hasLrc) {
        const domNodes = document.querySelectorAll(
          "ytmusic-description-shelf-renderer yt-formatted-string.description, ytmusic-description-shelf-renderer .description"
        );
        let domText = "";
        for (const n of domNodes) {
          const t = (n.textContent || "").trim();
          if (t.length > 40) {
            domText = t;
            break;
          }
        }
        if (domText) {
          runtime.lyricsData = {
            videoId: (result && result.videoId) || runtime.currentVideoId,
            synced: false,
            lines: [],
            plainLyrics: domText,
            source: "YouTube Music",
          };
          runtime.activeLyricIdx = -1;
          renderLyricsPanel();
          return;
        }
      }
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
