// Pear Desktop Rust - Extended Convenience & UX Plugins (Trusted-Types-Safe)
(function () {
  if (window.__PEAR_PLUGINS_EXTRA_INIT__) return;
  window.__PEAR_PLUGINS_EXTRA_INIT__ = true;

  window.__PEAR_PLUGINS_EXT__ = window.__PEAR_PLUGINS_EXT__ || [];

  function getPlugins() {
    return window.__PEAR_PLUGINS__;
  }

  function getRuntime() {
    const p = getPlugins();
    return p && typeof p.getRuntime === "function" ? p.getRuntime() : null;
  }

  function isEnabled(id) {
    const rt = getRuntime();
    return Boolean(rt && rt.config && rt.config.plugins && rt.config.plugins[id] && rt.config.plugins[id].enabled);
  }

  function pCfg(id) {
    const rt = getRuntime();
    return (rt && rt.config && rt.config.plugins && rt.config.plugins[id]) || {};
  }

  function getCtrl() {
    const rt = getRuntime();
    return (rt && rt.ctrl) || window.__PEAR_CONTROL__ || null;
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

  function clearChildren(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function formatTime(secs) {
    const s = Math.max(0, Math.floor(Number(secs) || 0));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const r = s % 60;
    if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
    return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
  }

  // --- Shared Popover Manager ---
  let activePopover = null;
  let activePopoverOwner = "";

  function closePopover() {
    if (activePopover) {
      activePopover.remove();
      activePopover = null;
      activePopoverOwner = "";
    }
  }

  document.addEventListener("click", (e) => {
    if (activePopover && !activePopover.contains(e.target) && !e.target.closest(".pear-pill-btn")) {
      closePopover();
    }
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && activePopover) closePopover();
  });

  function togglePopover(ownerId, anchorEl, buildFn) {
    if (activePopover && activePopoverOwner === ownerId) {
      closePopover();
      return;
    }
    closePopover();
    if (!document.body || !anchorEl) return;
    const pop = el("div", "pear-popover");
    buildFn(pop);
    document.body.appendChild(pop);
    const rect = anchorEl.getBoundingClientRect();
    const popRect = pop.getBoundingClientRect();
    const left = Math.max(8, Math.min(window.innerWidth - popRect.width - 8, rect.right - popRect.width));
    const top = Math.max(8, rect.top - popRect.height - 8);
    pop.style.left = left + "px";
    pop.style.top = top + "px";
    activePopover = pop;
    activePopoverOwner = ownerId;
  }

  // =========================================================================
  // 1. Sleep Timer
  // =========================================================================
  const sleepState = {
    mode: "off", // "off" | "countdown" | "end-of-track"
    endAtMs: 0,
    timerId: null,
    preFadeVol: null,
    lastPillText: "Timer",
  };

  function stopSleepTimer(restoreVol) {
    if (sleepState.timerId) {
      clearInterval(sleepState.timerId);
      sleepState.timerId = null;
    }
    if (restoreVol && sleepState.preFadeVol !== null) {
      const v = document.querySelector("video");
      if (v) v.volume = sleepState.preFadeVol;
    }
    sleepState.mode = "off";
    sleepState.endAtMs = 0;
    sleepState.preFadeVol = null;
    sleepState.lastPillText = "Timer";
    const btn = document.getElementById("pear-sleep-pill");
    if (btn) btn.textContent = "Timer";
  }

  function startSleepCountdown(minutes) {
    stopSleepTimer(true);
    const mins = Math.max(1, Math.min(480, Number(minutes) || 30));
    sleepState.mode = "countdown";
    sleepState.endAtMs = Date.now() + mins * 60_000;
    const ctrl = getCtrl();
    if (ctrl) ctrl.showToast(`Sleep timer set for ${mins}m`, 2200);

    const tick = () => {
      if (!isEnabled("sleep-timer")) {
        stopSleepTimer(true);
        return;
      }
      const remMs = sleepState.endAtMs - Date.now();
      const btn = document.getElementById("pear-sleep-pill");
      if (remMs <= 0) {
        const v = document.querySelector("video");
        const restore = sleepState.preFadeVol;
        stopSleepTimer(false);
        if (v) {
          v.pause();
          if (restore !== null) v.volume = restore;
        } else if (ctrl) {
          ctrl.pause();
        }
        if (ctrl) ctrl.showToast("Sleep timer finished: playback paused", 3000);
        return;
      }
      const txt = formatTime(Math.ceil(remMs / 1000));
      sleepState.lastPillText = txt;
      if (btn) btn.textContent = txt;

      const fadeEnabled = pCfg("sleep-timer").fadeOut !== false;
      if (fadeEnabled && remMs <= 10_000) {
        const v = document.querySelector("video");
        if (v) {
          if (sleepState.preFadeVol === null) sleepState.preFadeVol = v.volume;
          v.volume = Math.max(0.02, sleepState.preFadeVol * (remMs / 10_000));
        }
      }
    };
    tick();
    sleepState.timerId = setInterval(tick, 1000);
  }

  function startSleepEndOfTrack() {
    stopSleepTimer(true);
    sleepState.mode = "end-of-track";
    sleepState.lastPillText = "End";
    const btn = document.getElementById("pear-sleep-pill");
    if (btn) btn.textContent = "End";
    const ctrl = getCtrl();
    if (ctrl) ctrl.showToast("Playback will pause after this track", 2400);
  }

  window.__PEAR_SLEEP_TIMER__ = {
    start: startSleepCountdown,
    endOfTrack: startSleepEndOfTrack,
    cancel: () => stopSleepTimer(true),
    getState: () => sleepState,
  };

  // =========================================================================
  // 2. Mini Player
  // =========================================================================
  function renderMiniPlayerOverlay() {
    if (!document.body) return;
    let root = document.getElementById("pear-mini-player");
    const ctrl = getCtrl();
    const st = ctrl && ctrl.getState ? ctrl.getState() : null;
    const active = Boolean(st && st.runtimeStatus && st.runtimeStatus.miniPlayerActive);
    if (!active) {
      if (root) root.remove();
      return;
    }
    if (!root) {
      root = el("div", "pear-mini-player");
      root.id = "pear-mini-player";

      const row = el("div", "pear-mini-row");
      const art = el("img", "pear-mini-art");
      art.id = "pear-mini-art";
      art.alt = "Album art";

      const meta = el("div", "pear-mini-meta");
      const titleEl = el("div", "pear-mini-title", "Nothing playing");
      titleEl.id = "pear-mini-title";
      const artistEl = el("div", "pear-mini-artist", "YouTube Music");
      artistEl.id = "pear-mini-artist";
      meta.appendChild(titleEl);
      meta.appendChild(artistEl);

      const controls = el("div", "pear-mini-controls");
      const prevBtn = el("button", "pear-mini-btn", "⏮");
      prevBtn.type = "button";
      prevBtn.setAttribute("aria-label", "Previous track");
      prevBtn.addEventListener("click", () => ctrl && ctrl.previous());

      const playBtn = el("button", "pear-mini-btn pear-mini-btn--primary", "⏯");
      playBtn.id = "pear-mini-play";
      playBtn.type = "button";
      playBtn.setAttribute("aria-label", "Play or Pause");
      playBtn.addEventListener("click", () => ctrl && ctrl.togglePlay());

      const nextBtn = el("button", "pear-mini-btn", "⏭");
      nextBtn.type = "button";
      nextBtn.setAttribute("aria-label", "Next track");
      nextBtn.addEventListener("click", () => ctrl && ctrl.next());

      const expandBtn = el("button", "pear-mini-btn", "⤢");
      expandBtn.type = "button";
      expandBtn.title = "Exit Mini Player (Esc)";
      expandBtn.setAttribute("aria-label", "Exit Mini Player");
      expandBtn.addEventListener("click", () => {
        if (ctrl) ctrl.postIpc({ type: "setMiniPlayer", enabled: false });
      });

      controls.appendChild(prevBtn);
      controls.appendChild(playBtn);
      controls.appendChild(nextBtn);
      controls.appendChild(expandBtn);

      row.appendChild(art);
      row.appendChild(meta);
      row.appendChild(controls);

      const bottom = el("div", "pear-mini-bottom");
      const timeCur = el("span", "pear-mini-time", "00:00");
      timeCur.id = "pear-mini-cur";
      const seek = el("input", "pear-mini-seek");
      seek.id = "pear-mini-seek";
      seek.type = "range";
      seek.min = "0";
      seek.max = "100";
      seek.value = "0";
      seek.setAttribute("aria-label", "Track position");
      seek.addEventListener("input", () => {
        const v = document.querySelector("video");
        if (v && Number.isFinite(v.duration) && v.duration > 0) {
          v.currentTime = (Number(seek.value) / 100) * v.duration;
        }
      });
      const timeDur = el("span", "pear-mini-time", "00:00");
      timeDur.id = "pear-mini-dur";
      const vol = el("input", "pear-mini-vol");
      vol.id = "pear-mini-vol";
      vol.type = "range";
      vol.min = "0";
      vol.max = "100";
      vol.setAttribute("aria-label", "Volume");
      vol.addEventListener("input", () => {
        if (ctrl) ctrl.setVolume(Number(vol.value));
      });

      bottom.appendChild(timeCur);
      bottom.appendChild(seek);
      bottom.appendChild(timeDur);
      bottom.appendChild(vol);

      root.appendChild(row);
      root.appendChild(bottom);
      document.body.appendChild(root);
    }

    const song = st && st.currentSong;
    const art = document.getElementById("pear-mini-art");
    const titleEl = document.getElementById("pear-mini-title");
    const artistEl = document.getElementById("pear-mini-artist");
    if (song) {
      if (art && song.imageSrc) art.src = song.imageSrc;
      if (titleEl) titleEl.textContent = song.title || "Unknown Track";
      if (artistEl) artistEl.textContent = song.artist || "YouTube Music";
    }
    const v = document.querySelector("video");
    const playBtn = document.getElementById("pear-mini-play");
    const vol = document.getElementById("pear-mini-vol");
    if (v) {
      if (playBtn) playBtn.textContent = v.paused ? "▶" : "⏸";
      if (vol) vol.value = String(Math.round((v.volume || 0) * 100));
    }
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && document.documentElement && document.documentElement.classList.contains("pear-mini-player")) {
      const ctrl = getCtrl();
      if (ctrl) ctrl.postIpc({ type: "setMiniPlayer", enabled: false });
    }
  });

  // =========================================================================
  // 3. Resume Playback Position
  // =========================================================================
  const RESUME_KEY = "pear_resume_positions_v1";
  let lastResumeSavedAt = 0;
  let resumePromptedForId = "";

  function loadResumeMap() {
    try {
      const raw = localStorage.getItem(RESUME_KEY);
      const parsed = raw ? JSON.parse(raw) : {};
      return parsed && typeof parsed === "object" ? parsed : {};
    } catch (_) {
      return {};
    }
  }

  function saveResumeMap(map) {
    try {
      const entries = Object.entries(map).sort((a, b) => (b[1].ts || 0) - (a[1].ts || 0)).slice(0, 50);
      localStorage.setItem(RESUME_KEY, JSON.stringify(Object.fromEntries(entries)));
    } catch (_) {}
  }

  function tryResumePosition(video) {
    if (!isEnabled("resume-position") || !video) return;
    const rt = getRuntime();
    const vid = rt && rt.currentVideoId;
    if (!vid || resumePromptedForId === vid) return;
    const cfg = pCfg("resume-position");
    const minDur = Math.max(30, Number(cfg.minDurationSecs || 300));
    if (!Number.isFinite(video.duration) || video.duration < minDur) return;

    const map = loadResumeMap();
    const rec = map[vid];
    if (!rec || !Number.isFinite(rec.pos) || rec.pos < 10 || rec.pos >= video.duration - 15) return;

    resumePromptedForId = vid;
    const ctrl = getCtrl();
    const pos = rec.pos;
    if (cfg.autoSeek !== false) {
      video.currentTime = pos;
      if (ctrl && typeof ctrl.showActionToast === "function") {
        ctrl.showActionToast(
          `Resumed at ${formatTime(pos)}`,
          "Start over",
          () => {
            const vNow = document.querySelector("video");
            if (vNow) vNow.currentTime = 0;
          },
          4500
        );
      }
    } else if (ctrl && typeof ctrl.showActionToast === "function") {
      ctrl.showActionToast(
        `Saved position: ${formatTime(pos)}`,
        "Resume",
        () => {
          const vNow = document.querySelector("video");
          if (vNow) vNow.currentTime = pos;
        },
        6000
      );
    }
  }

  // =========================================================================
  // 4. Audio Profiles per Device
  // =========================================================================
  let lastAppliedProfileSink = "";

  function applyAudioProfileForActiveDevice(force) {
    if (!isEnabled("audio-profiles")) return;
    const cfg = pCfg("audio-profiles");
    const profiles = cfg.profiles && typeof cfg.profiles === "object" ? cfg.profiles : {};
    const sinkId = isEnabled("custom-output-device") ? (pCfg("custom-output-device").sinkId || "default") : "default";
    if (!force && lastAppliedProfileSink === sinkId) return;
    const prof = profiles[sinkId];
    if (!prof) return;
    lastAppliedProfileSink = sinkId;

    const ctrl = getCtrl();
    const plugins = getPlugins();
    const presets = window.__PEAR_EQ_PRESETS__ || {};
    const bands = Array.isArray(prof.bands) ? prof.bands : (presets[prof.preset] || null);

    if (bands && plugins && typeof plugins.setEqualizerLive === "function") {
      plugins.setEqualizerLive(bands, Number(prof.preampDb || 0));
      if (ctrl) {
        ctrl.postIpc({
          type: "updatePluginConfig",
          plugin_id: "equalizer",
          patch: { enabled: true, bands, preampDb: Number(prof.preampDb || 0), preset: prof.preset || "" },
        });
      }
    }
    if (typeof prof.volume === "number" && Number.isFinite(prof.volume) && ctrl) {
      ctrl.setVolume(Math.max(0, Math.min(100, prof.volume)));
    }
    if (ctrl) ctrl.showToast(`Audio profile applied: ${prof.label || prof.preset || "Device"}`, 2000);
  }

  // =========================================================================
  // 5. Command Palette (Ctrl+K)
  // =========================================================================
  const paletteState = {
    overlay: null,
    selectedIdx: 0,
    filtered: [],
  };

  function buildPaletteCommands() {
    const ctrl = getCtrl();
    const rt = getRuntime();
    const cmds = [
      { label: "Playback: Play / Pause", hint: "Action", run: () => ctrl && ctrl.togglePlay() },
      { label: "Playback: Next Track", hint: "Action", run: () => ctrl && ctrl.next() },
      { label: "Playback: Previous Track", hint: "Action", run: () => ctrl && ctrl.previous() },
      { label: "Playback: Like Current Track", hint: "Action", run: () => ctrl && ctrl.like() },
      { label: "Playback: Shuffle", hint: "Action", run: () => ctrl && ctrl.shuffle() },
      { label: "Open Pear Desktop Settings", hint: "Ctrl+,", run: () => ctrl && ctrl.openSettings() },
      {
        label: "Mini Player: Toggle Compact Mode",
        hint: "Window",
        run: () => {
          const st = ctrl && ctrl.getState ? ctrl.getState() : null;
          const cur = Boolean(st && st.runtimeStatus && st.runtimeStatus.miniPlayerActive);
          if (ctrl) ctrl.postIpc({ type: "setMiniPlayer", enabled: !cur });
        },
      },
      { label: "Sleep Timer: 15 minutes", hint: "Timer", run: () => startSleepCountdown(15) },
      { label: "Sleep Timer: 30 minutes", hint: "Timer", run: () => startSleepCountdown(30) },
      { label: "Sleep Timer: End of track", hint: "Timer", run: () => startSleepEndOfTrack() },
      { label: "Sleep Timer: Cancel", hint: "Timer", run: () => stopSleepTimer(true) },
    ];

    const presets = window.__PEAR_EQ_PRESETS__ || {};
    for (const [name, bands] of Object.entries(presets)) {
      cmds.push({
        label: `Equalizer Preset: ${name}`,
        hint: "EQ",
        run: () => {
          if (ctrl) {
            ctrl.postIpc({
              type: "updatePluginConfig",
              plugin_id: "equalizer",
              patch: { enabled: true, preset: name, bands },
            });
            ctrl.showToast(`EQ Preset: ${name}`, 1800);
          }
        },
      });
    }

    const st = ctrl && ctrl.getState ? ctrl.getState() : null;
    const catalog = (st && st.bootstrap && st.bootstrap.catalog) || [];
    for (const p of catalog) {
      const enabled = Boolean(rt && rt.config && rt.config.plugins && rt.config.plugins[p.id] && rt.config.plugins[p.id].enabled);
      cmds.push({
        label: `${enabled ? "Disable" : "Enable"} Plugin: ${p.name}`,
        hint: p.category,
        run: () => {
          if (ctrl) {
            ctrl.postIpc({ type: "setPluginEnabled", plugin_id: p.id, enabled: !enabled });
            ctrl.showToast(`${p.name}: ${!enabled ? "enabled" : "disabled"}`, 1800);
          }
        },
      });
    }
    return cmds;
  }

  function closeCommandPalette() {
    if (paletteState.overlay) {
      paletteState.overlay.classList.add("hidden");
    }
  }

  function renderPaletteList(listEl, query) {
    clearChildren(listEl);
    const q = (query || "").trim().toLowerCase();
    const all = buildPaletteCommands();
    paletteState.filtered = all.filter((c) => !q || c.label.toLowerCase().includes(q) || c.hint.toLowerCase().includes(q)).slice(0, 30);
    if (paletteState.selectedIdx >= paletteState.filtered.length) {
      paletteState.selectedIdx = Math.max(0, paletteState.filtered.length - 1);
    }
    if (!paletteState.filtered.length) {
      listEl.appendChild(el("div", "pear-cmd-empty", "No matching commands"));
      return;
    }
    paletteState.filtered.forEach((cmd, idx) => {
      const item = el("button", "pear-cmd-item" + (idx === paletteState.selectedIdx ? " selected" : ""));
      item.type = "button";
      item.appendChild(el("span", "", cmd.label));
      item.appendChild(el("span", "pear-meta-tag", cmd.hint));
      item.addEventListener("click", () => {
        closeCommandPalette();
        cmd.run();
      });
      listEl.appendChild(item);
    });
  }

  function openCommandPalette() {
    if (!document.body) return;
    if (!paletteState.overlay) {
      const overlay = el("div", "pear-cmd-overlay hidden");
      overlay.id = "pear-cmd-palette";
      overlay.addEventListener("click", (e) => {
        if (e.target === overlay) closeCommandPalette();
      });
      const box = el("div", "pear-cmd-box");
      const input = el("input", "pear-input pear-cmd-input");
      input.placeholder = "Type a command, preset, or plugin...";
      input.setAttribute("aria-label", "Command palette search");
      const list = el("div", "pear-cmd-list");

      input.addEventListener("input", () => {
        paletteState.selectedIdx = 0;
        renderPaletteList(list, input.value);
      });
      box.addEventListener("keydown", (e) => {
        e.stopPropagation();
        if (e.key === "Escape") {
          e.preventDefault();
          closeCommandPalette();
        } else if (e.key === "ArrowDown") {
          e.preventDefault();
          if (paletteState.filtered.length) {
            paletteState.selectedIdx = (paletteState.selectedIdx + 1) % paletteState.filtered.length;
            renderPaletteList(list, input.value);
          }
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          if (paletteState.filtered.length) {
            paletteState.selectedIdx = (paletteState.selectedIdx - 1 + paletteState.filtered.length) % paletteState.filtered.length;
            renderPaletteList(list, input.value);
          }
        } else if (e.key === "Enter") {
          e.preventDefault();
          const chosen = paletteState.filtered[paletteState.selectedIdx];
          if (chosen) {
            closeCommandPalette();
            chosen.run();
          }
        }
      });

      box.appendChild(input);
      box.appendChild(list);
      overlay.appendChild(box);
      document.body.appendChild(overlay);
      paletteState.overlay = overlay;
    }
    const input = paletteState.overlay.querySelector(".pear-cmd-input");
    const list = paletteState.overlay.querySelector(".pear-cmd-list");
    paletteState.selectedIdx = 0;
    if (input) input.value = "";
    if (list) renderPaletteList(list, "");
    paletteState.overlay.classList.remove("hidden");
    if (input) input.focus();
  }

  window.__PEAR_COMMAND_PALETTE__ = { open: openCommandPalette, close: closeCommandPalette };

  document.addEventListener("keydown", (e) => {
    if (!isEnabled("command-palette")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && (e.key || "").toLowerCase() === "k") {
      e.preventDefault();
      if (paletteState.overlay && !paletteState.overlay.classList.contains("hidden")) {
        closeCommandPalette();
      } else {
        openCommandPalette();
      }
    }
  });

  // =========================================================================
  // 6. A-B Loop & Bookmarks
  // =========================================================================
  const BOOKMARKS_KEY = "pear_bookmarks_v1";
  const abState = {
    videoId: "",
    a: null,
    b: null,
  };

  function loadBookmarks() {
    try {
      const raw = localStorage.getItem(BOOKMARKS_KEY);
      const parsed = raw ? JSON.parse(raw) : {};
      return parsed && typeof parsed === "object" ? parsed : {};
    } catch (_) {
      return {};
    }
  }

  function saveBookmarks(map) {
    try {
      localStorage.setItem(BOOKMARKS_KEY, JSON.stringify(map));
    } catch (_) {}
  }

  function renderAbProgressMarker() {
    const progress = document.querySelector("#progress-bar");
    if (!progress) return;
    let marker = progress.querySelector(".pear-ab-range");
    const v = document.querySelector("video");
    const dur = v && Number.isFinite(v.duration) && v.duration > 0 ? v.duration : 0;
    if (!isEnabled("ab-loop") || abState.a === null || abState.b === null || abState.b <= abState.a || !dur) {
      if (marker) marker.remove();
      return;
    }
    if (!marker) {
      marker = el("div", "pear-ab-range");
      progress.appendChild(marker);
    }
    const leftPct = Math.max(0, Math.min(100, (abState.a / dur) * 100));
    const widthPct = Math.max(0.5, Math.min(100 - leftPct, ((abState.b - abState.a) / dur) * 100));
    marker.style.left = leftPct + "%";
    marker.style.width = widthPct + "%";
  }

  // =========================================================================
  // 7. Loudness Normalization
  // =========================================================================
  let lastNormTickMs = 0;
  let normEmaDb = -16;
  let normBuf = null;

  function updateLoudnessNormalization() {
    if (!isEnabled("loudness-normalization") || document.hidden) return;
    const now = performance.now();
    if (now - lastNormTickMs < 250) return;
    lastNormTickMs = now;

    const plugins = getPlugins();
    const nodes = plugins && typeof plugins.getAudioNodes === "function" ? plugins.getAudioNodes() : null;
    if (!nodes || !nodes.analyserNode || !nodes.normGainNode || !nodes.audioCtx) return;

    if (!normBuf || normBuf.length !== nodes.analyserNode.fftSize) {
      normBuf = new Uint8Array(nodes.analyserNode.fftSize);
    }
    nodes.analyserNode.getByteTimeDomainData(normBuf);
    let sumSq = 0;
    for (let i = 0; i < normBuf.length; i++) {
      const s = (normBuf[i] - 128) / 128;
      sumSq += s * s;
    }
    const rms = Math.sqrt(sumSq / normBuf.length);
    if (rms < 0.005) return; // Silence, do not pump noise floor

    const currentDb = 20 * Math.log10(rms);
    normEmaDb = normEmaDb * 0.85 + currentDb * 0.15;

    const cfg = pCfg("loudness-normalization");
    const targetDb = Number(cfg.targetLufs || -14);
    const maxBoostDb = Math.max(0, Math.min(12, Number(cfg.maxBoostDb ?? 6)));
    const gainDb = Math.max(-12, Math.min(maxBoostDb, targetDb - normEmaDb));
    const linearGain = Math.pow(10, gainDb / 20);
    nodes.normGainNode.gain.setTargetAtTime(linearGain, nodes.audioCtx.currentTime, 0.35);
  }

  // =========================================================================
  // 8. Quick Track Actions
  // =========================================================================
  function buildTrackUrl(videoId, timestampSec) {
    const strip = Boolean(pCfg("quick-track-actions").stripMusicSubdomain);
    const host = strip ? "https://www.youtube.com" : "https://music.youtube.com";
    const tPart = typeof timestampSec === "number" && timestampSec > 0 ? `&t=${Math.floor(timestampSec)}` : "";
    return `${host}/watch?v=${videoId}${tPart}`;
  }

  function copyCurrentTrackText() {
    const ctrl = getCtrl();
    const st = ctrl && ctrl.getState ? ctrl.getState() : null;
    const song = st && st.currentSong;
    if (!song || !ctrl) return;
    const tpl = String(pCfg("quick-track-actions").copyTemplate || "{artist} - {title}");
    const text = tpl
      .replace("{artist}", song.artist || "Unknown Artist")
      .replace("{title}", song.title || "Unknown Title")
      .replace("{album}", song.album || "");
    ctrl.copyText(text);
    ctrl.showToast("Copied: " + text, 2000);
  }

  // =========================================================================
  // 9. Auto-Confirm When Paused, Playlist Searcher, Autoplay Playlist
  // =========================================================================
  let lastAutoConfirmAt = 0;

  function checkAutoConfirmDialog() {
    if (!isEnabled("auto-confirm-when-paused")) return;
    const now = Date.now();
    if (now - lastAutoConfirmAt < 1500) return;
    const dialog = document.querySelector("ytmusic-you-there-renderer");
    if (!dialog) return;
    const paper = dialog.closest("tp-yt-paper-dialog");
    if (paper && (paper.style.display === "none" || paper.getAttribute("aria-hidden") === "true")) {
      return;
    }
    const btn = dialog.querySelector("yt-button-renderer button, #confirm-button button, button");
    if (btn && typeof btn.click === "function") {
      lastAutoConfirmAt = now;
      btn.click();
      const v = document.querySelector("video");
      if (v && v.paused) v.play().catch(() => {});
      if (pCfg("auto-confirm-when-paused").showToast) {
        const ctrl = getCtrl();
        if (ctrl) ctrl.showToast("Auto-confirmed playback", 1800);
      }
    }
  }

  function applyPlaylistFilter(shelf, query) {
    const q = (query || "").trim().toLowerCase();
    const items = shelf.querySelectorAll("ytmusic-responsive-list-item-renderer");
    let shown = 0;
    items.forEach((item) => {
      const match = !q || (item.textContent || "").toLowerCase().includes(q);
      item.style.display = match ? "" : "none";
      if (match) shown++;
    });
    const countEl = document.getElementById("pear-playlist-search-count");
    if (countEl) {
      countEl.textContent = q ? `${shown} / ${items.length}` : `${items.length}`;
    }
  }

  function syncPlaylistSearchBar() {
    const existing = document.getElementById("pear-playlist-search-bar");
    if (!isEnabled("playlist-search")) {
      if (existing) {
        const shelf = existing.parentElement;
        if (shelf) applyPlaylistFilter(shelf, "");
        existing.remove();
      }
      return;
    }
    const shelf = document.querySelector("ytmusic-playlist-shelf-renderer");
    if (!shelf) {
      if (existing) existing.remove();
      return;
    }
    if (existing && existing.parentElement === shelf) return;
    if (existing) existing.remove();

    const bar = el("div", "pear-playlist-search-bar");
    bar.id = "pear-playlist-search-bar";
    const input = el("input", "pear-input");
    input.placeholder = "Filter tracks in playlist...";
    input.setAttribute("aria-label", "Filter tracks in playlist");
    const countEl = el("span", "pear-meta-tag");
    countEl.id = "pear-playlist-search-count";
    const clearBtn = el("button", "pear-btn", "Clear");
    clearBtn.type = "button";
    clearBtn.addEventListener("click", () => {
      input.value = "";
      applyPlaylistFilter(shelf, "");
      input.focus();
    });
    input.addEventListener("input", () => applyPlaylistFilter(shelf, input.value));
    bar.appendChild(input);
    bar.appendChild(countEl);
    bar.appendChild(clearBtn);
    shelf.prepend(bar);
    applyPlaylistFilter(shelf, "");
  }

  function tryAutoplayRequestedPlaylist() {
    let targetPid = "";
    try {
      targetPid = sessionStorage.getItem("pear_autoplay_playlist") || "";
    } catch (_) {}
    if (!targetPid) return;
    try {
      const u = new URL(location.href);
      if (u.searchParams.get("list") !== targetPid) return;
    } catch (_) {
      return;
    }
    const playBtn = document.querySelector(
      "ytmusic-detail-header-renderer #buttons yt-button-renderer button, ytmusic-responsive-header-renderer .actions-container button"
    );
    if (playBtn && typeof playBtn.click === "function") {
      try { sessionStorage.removeItem("pear_autoplay_playlist"); } catch (_) {}
      playBtn.click();
    }
  }

  // =========================================================================
  // Register Extension Hooks with plugins.js
  // =========================================================================
  window.__PEAR_PLUGINS_EXT__.push({
    pillSig() {
      return [
        isEnabled("sleep-timer") ? `st:${sleepState.lastPillText}` : "st0",
        isEnabled("mini-player") ? "mp1" : "mp0",
        isEnabled("ab-loop") ? `ab:${abState.a ?? ""}-${abState.b ?? ""}` : "ab0",
        isEnabled("quick-track-actions") ? "qta1" : "qta0",
      ].join("|");
    },
    onPlayerBarPills(wrap) {
      const ctrl = getCtrl();
      if (isEnabled("sleep-timer")) {
        const stBtn = el("button", "pear-pill-btn", sleepState.lastPillText);
        stBtn.id = "pear-sleep-pill";
        stBtn.type = "button";
        stBtn.title = "Sleep Timer";
        stBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          togglePopover("sleep-timer", stBtn, (pop) => {
            pop.appendChild(el("div", "pear-popover-title", "Sleep Timer"));
            const grid = el("div", "pear-popover-row");
            for (const m of [15, 30, 45, 60]) {
              const b = el("button", "pear-btn", `${m}m`);
              b.type = "button";
              b.addEventListener("click", () => {
                startSleepCountdown(m);
                closePopover();
              });
              grid.appendChild(b);
            }
            pop.appendChild(grid);
            const endBtn = el("button", "pear-btn", "End of current track");
            endBtn.type = "button";
            endBtn.addEventListener("click", () => {
              startSleepEndOfTrack();
              closePopover();
            });
            pop.appendChild(endBtn);
            if (sleepState.mode !== "off") {
              const cancelBtn = el("button", "pear-btn", "Cancel timer");
              cancelBtn.type = "button";
              cancelBtn.addEventListener("click", () => {
                stopSleepTimer(true);
                closePopover();
              });
              pop.appendChild(cancelBtn);
            }
          });
        });
        wrap.appendChild(stBtn);
      }

      if (isEnabled("ab-loop")) {
        const abBtn = el("button", "pear-pill-btn", abState.a !== null && abState.b !== null ? "A-B*" : "A-B");
        abBtn.type = "button";
        abBtn.title = "A-B Loop & Bookmarks";
        abBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          togglePopover("ab-loop", abBtn, (pop) => {
            pop.appendChild(el("div", "pear-popover-title", "A-B Loop & Bookmarks"));
            const row = el("div", "pear-popover-row");
            const v = document.querySelector("video");
            const cur = v ? v.currentTime : 0;

            const setA = el("button", "pear-btn", abState.a !== null ? `A: ${formatTime(abState.a)}` : "Set A");
            setA.type = "button";
            setA.addEventListener("click", () => {
              abState.a = cur;
              if (abState.b !== null && abState.b <= abState.a) abState.b = null;
              renderAbProgressMarker();
              closePopover();
            });

            const setB = el("button", "pear-btn", abState.b !== null ? `B: ${formatTime(abState.b)}` : "Set B");
            setB.type = "button";
            setB.addEventListener("click", () => {
              abState.b = cur;
              if (abState.a === null) abState.a = 0;
              renderAbProgressMarker();
              closePopover();
            });

            const clr = el("button", "pear-btn", "Clear");
            clr.type = "button";
            clr.addEventListener("click", () => {
              abState.a = null;
              abState.b = null;
              renderAbProgressMarker();
              closePopover();
            });

            row.appendChild(setA);
            row.appendChild(setB);
            row.appendChild(clr);
            pop.appendChild(row);

            const rt = getRuntime();
            const vid = (rt && rt.currentVideoId) || "";
            const addBm = el("button", "pear-btn", `+ Bookmark (${formatTime(cur)})`);
            addBm.type = "button";
            addBm.addEventListener("click", () => {
              if (!vid) return;
              const map = loadBookmarks();
              const list = Array.isArray(map[vid]) ? map[vid] : [];
              list.push({ pos: Math.floor(cur), label: formatTime(cur) });
              map[vid] = list.slice(0, 20);
              saveBookmarks(map);
              closePopover();
              if (ctrl) ctrl.showToast(`Bookmark saved at ${formatTime(cur)}`, 1800);
            });
            pop.appendChild(addBm);

            const bms = (vid && loadBookmarks()[vid]) || [];
            if (bms.length) {
              const bmList = el("div", "pear-popover-list");
              bms.forEach((bm, idx) => {
                const item = el("div", "pear-popover-row");
                const jump = el("button", "pear-btn", bm.label);
                jump.type = "button";
                jump.addEventListener("click", () => {
                  if (ctrl) ctrl.seekTo(bm.pos);
                  closePopover();
                });
                const del = el("button", "pear-btn", "×");
                del.type = "button";
                del.setAttribute("aria-label", "Delete bookmark");
                del.addEventListener("click", () => {
                  const map = loadBookmarks();
                  if (Array.isArray(map[vid])) {
                    map[vid].splice(idx, 1);
                    saveBookmarks(map);
                  }
                  closePopover();
                });
                item.appendChild(jump);
                item.appendChild(del);
                bmList.appendChild(item);
              });
              pop.appendChild(bmList);
            }
          });
        });
        wrap.appendChild(abBtn);
      }

      if (isEnabled("quick-track-actions")) {
        const qtaBtn = el("button", "pear-pill-btn", "⋯");
        qtaBtn.type = "button";
        qtaBtn.setAttribute("aria-label", "Quick Track Actions");
        qtaBtn.title = "Quick Track Actions";
        qtaBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          togglePopover("quick-track-actions", qtaBtn, (pop) => {
            pop.appendChild(el("div", "pear-popover-title", "Quick Track Actions"));
            const st = ctrl && ctrl.getState ? ctrl.getState() : null;
            const song = st && st.currentSong;
            const rt = getRuntime();
            const actions = [
              ["Copy Artist - Title", () => copyCurrentTrackText()],
              [
                "Copy Track URL",
                () => {
                  if (song && song.videoId && ctrl) {
                    const url = buildTrackUrl(song.videoId);
                    ctrl.copyText(url);
                    ctrl.showToast("Copied track URL", 1800);
                  }
                },
              ],
              [
                "Copy URL at Current Time",
                () => {
                  const v = document.querySelector("video");
                  const t = v ? Math.floor(v.currentTime || 0) : 0;
                  if (song && song.videoId && ctrl) {
                    const url = buildTrackUrl(song.videoId, t);
                    ctrl.copyText(url);
                    ctrl.showToast(`Copied URL at ${formatTime(t)}`, 1800);
                  }
                },
              ],
              [
                "Open in Browser",
                () => {
                  if (song && song.videoId && ctrl) {
                    ctrl.postIpc({ type: "openExternal", url: `https://music.youtube.com/watch?v=${song.videoId}` });
                  }
                },
              ],
              [
                "Open Cover Art",
                () => {
                  if (song && song.imageSrc && ctrl) {
                    ctrl.postIpc({ type: "openExternal", url: song.imageSrc });
                  }
                },
              ],
              [
                "Copy Lyrics",
                () => {
                  const lyr = rt && rt.lyricsData;
                  if (!lyr || !ctrl) return;
                  const txt = lyr.synced && Array.isArray(lyr.lines)
                    ? lyr.lines.map((l) => l.text).join("\n")
                    : (lyr.plainLyrics || "");
                  if (txt) {
                    ctrl.copyText(txt);
                    ctrl.showToast("Copied lyrics", 1800);
                  } else {
                    ctrl.showToast("No lyrics loaded for this track", 2000);
                  }
                },
              ],
            ];
            for (const [label, fn] of actions) {
              const b = el("button", "pear-btn", label);
              b.type = "button";
              b.addEventListener("click", () => {
                fn();
                closePopover();
              });
              pop.appendChild(b);
            }
          });
        });
        wrap.appendChild(qtaBtn);
      }

      if (isEnabled("mini-player")) {
        const mpBtn = el("button", "pear-pill-btn", "Mini");
        mpBtn.type = "button";
        mpBtn.title = "Switch to Mini Player";
        mpBtn.addEventListener("click", () => {
          if (ctrl) ctrl.postIpc({ type: "setMiniPlayer", enabled: true });
        });
        wrap.appendChild(mpBtn);
      }
    },
    onConfig() {
      if (!isEnabled("sleep-timer") && sleepState.mode !== "off") {
        stopSleepTimer(true);
      }
      if (!isEnabled("ab-loop")) {
        abState.a = null;
        abState.b = null;
        renderAbProgressMarker();
      }
      applyAudioProfileForActiveDevice(false);
      syncPlaylistSearchBar();
    },
    onEnsureUi() {
      checkAutoConfirmDialog();
      syncPlaylistSearchBar();
      tryAutoplayRequestedPlaylist();
    },
    onVideoAttached(video) {
      tryResumePosition(video);
    },
    onSongChanged(song) {
      const vid = (song && song.videoId) || "";
      if (sleepState.mode === "end-of-track") {
        stopSleepTimer(false);
        const v = document.querySelector("video");
        if (v) v.pause();
        const ctrl = getCtrl();
        if (ctrl) ctrl.showToast("Sleep timer: paused at track end", 3000);
      }
      if (abState.videoId !== vid && pCfg("ab-loop").clearOnTrackChange !== false) {
        abState.videoId = vid;
        abState.a = null;
        abState.b = null;
      }
      resumePromptedForId = "";
      normEmaDb = -16;
      renderAbProgressMarker();
      renderMiniPlayerOverlay();
    },
    onTimeUpdate(elapsed, video) {
      if (isEnabled("ab-loop") && abState.a !== null && abState.b !== null && abState.b > abState.a && video) {
        if (elapsed >= abState.b) {
          video.currentTime = abState.a;
        }
      }
      if (isEnabled("resume-position") && video && !video.paused) {
        const now = Date.now();
        if (now - lastResumeSavedAt >= 5000) {
          lastResumeSavedAt = now;
          const rt = getRuntime();
          const vid = rt && rt.currentVideoId;
          const minDur = Math.max(30, Number(pCfg("resume-position").minDurationSecs || 300));
          if (vid && Number.isFinite(video.duration) && video.duration >= minDur) {
            const map = loadResumeMap();
            if (elapsed >= video.duration - 15 || elapsed < 10) {
              delete map[vid];
            } else {
              map[vid] = { pos: Math.floor(elapsed), ts: now };
            }
            saveResumeMap(map);
          }
        }
      }
      updateLoudnessNormalization();
      const miniSeek = document.getElementById("pear-mini-seek");
      const miniCur = document.getElementById("pear-mini-cur");
      const miniDur = document.getElementById("pear-mini-dur");
      if (miniSeek && video && Number.isFinite(video.duration) && video.duration > 0) {
        miniSeek.value = String(Math.round((elapsed / video.duration) * 100));
        if (miniCur) miniCur.textContent = formatTime(elapsed);
        if (miniDur) miniDur.textContent = formatTime(video.duration);
      }
    },
    onPlaybackChanged() {
      renderMiniPlayerOverlay();
    },
    onMiniPlayerChanged() {
      renderMiniPlayerOverlay();
    },
  });
})();
