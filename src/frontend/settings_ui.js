// Pear Desktop Rust - Trusted-Types-Safe In-App Settings Modal (Operate Craft UI)
(function () {
  if (window.__PEAR_SETTINGS__) return;

  const SVG_NS = "http://www.w3.org/2000/svg";

  const state = {
    bootstrap: null,
    ctrl: null,
    activeTab: "plugins",
    search: "",
    category: "all",
    expandedPlugins: new Set(),
    overlay: null,
    cachedAudioDevices: null,
  };

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

  function clearChildren(node) {
    while (node.firstChild) node.removeChild(node.firstChild);
  }

  function createSvgIcon(paths, className, viewBox) {
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", viewBox || "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.8");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("aria-hidden", "true");
    if (className) svg.setAttribute("class", className);
    for (const d of paths) {
      const p = document.createElementNS(SVG_NS, "path");
      p.setAttribute("d", d);
      svg.appendChild(p);
    }
    return svg;
  }

  const ICONS = {
    brand: ["M12 3c2.5 0 4 2 4 4.2 0 1.4.8 2.4 1.9 3.6 1.2 1.3 2.1 2.7 2.1 4.7 0 3.6-2.9 6.5-8 6.5s-8-2.9-8-6.5c0-2 .9-3.4 2.1-4.7C7.2 9.6 8 8.6 8 7.2 8 5 9.5 3 12 3z", "M12 3c.5-1.2 1.7-2 3-2"],
    plugins: ["M12 2v4", "M8 6h8v4a4 4 0 0 1-8 0V6z", "M12 14v8", "M9 22h6"],
    options: ["M4 21v-7", "M4 10V3", "M12 21v-9", "M12 8V3", "M20 21v-5", "M20 12V3", "M1 14h6", "M9 8h6", "M17 16h6"],
    themes: ["M12 22a10 10 0 1 1 10-10c0 2.2-1.8 4-4 4h-2a2 2 0 0 0-2 2v2a2 2 0 0 1-2 2z", "M7.5 10.5h.01", "M12 7.5h.01", "M16.5 10.5h.01"],
    about: ["M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z", "M12 16v-4", "M12 8h.01"],
    search: ["M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z", "M21 21l-4.35-4.35"],
    close: ["M18 6L6 18", "M6 6l12 12"],
    chevron: ["M6 9l6 6 6-6"],
  };

  function t(key, fallback) {
    const map = state.bootstrap && state.bootstrap.i18n;
    return (map && map[key]) || fallback;
  }

  function getRuntimeStatus() {
    const st = state.ctrl && state.ctrl.getState ? state.ctrl.getState() : null;
    return (st && st.runtimeStatus) || {};
  }

  function createToggle(checked, onChange, ariaLabel) {
    const btn = el("button", "pear-toggle" + (checked ? " on" : ""));
    btn.type = "button";
    btn.setAttribute("role", "switch");
    btn.setAttribute("aria-checked", String(Boolean(checked)));
    if (ariaLabel) btn.setAttribute("aria-label", ariaLabel);
    btn.addEventListener("click", () => {
      const next = !btn.classList.contains("on");
      btn.classList.toggle("on", next);
      btn.setAttribute("aria-checked", String(next));
      onChange(next);
    });
    return btn;
  }

  function createLabeledToggle(label, checked, onChange) {
    const row = el("div", "pear-sub-row");
    row.appendChild(el("span", "", label));
    row.appendChild(createToggle(checked, onChange, label));
    return row;
  }

  function formatKeyCombo(e) {
    const parts = [];
    if (e.ctrlKey) parts.push("Ctrl");
    if (e.shiftKey) parts.push("Shift");
    if (e.altKey) parts.push("Alt");
    if (e.metaKey) parts.push("Super");
    const rawKey = e.key || "";
    const lower = rawKey.toLowerCase();
    if (["control", "shift", "alt", "meta"].includes(lower)) return "";
    let keyName = rawKey;
    if (lower === " ") keyName = "Space";
    else if (lower === "arrowleft") keyName = "Left";
    else if (lower === "arrowright") keyName = "Right";
    else if (lower === "arrowup") keyName = "Up";
    else if (lower === "arrowdown") keyName = "Down";
    else if (rawKey.length === 1) keyName = rawKey.toUpperCase();
    parts.push(keyName);
    return parts.join("+");
  }

  function createKeyCaptureField(label, value, onSave) {
    const field = el("div", "pear-field");
    field.appendChild(el("span", "", label));
    const row = el("div", "pear-inline-row");
    const input = el("input", "pear-input pear-key-input");
    input.readOnly = true;
    input.placeholder = "Press keys...";
    input.value = value || "";
    input.addEventListener("keydown", (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Backspace" || e.key === "Delete") {
        input.value = "";
        onSave("");
        return;
      }
      const combo = formatKeyCombo(e);
      if (combo) {
        input.value = combo;
        onSave(combo);
      }
    });
    const clr = el("button", "pear-btn", "Clear");
    clr.type = "button";
    clr.addEventListener("click", () => {
      input.value = "";
      onSave("");
    });
    row.appendChild(input);
    row.appendChild(clr);
    field.appendChild(row);
    return field;
  }

  function populateAudioDevicesInto(sel, selectedId) {
    const applyDevs = (devs) => {
      if (!sel.isConnected) return;
      for (const d of devs) {
        if (d.kind === "audiooutput") {
          const o = el("option", "", d.label || ("Device " + d.deviceId.slice(0, 8)));
          o.value = d.deviceId;
          if (selectedId === d.deviceId) o.selected = true;
          sel.appendChild(o);
        }
      }
    };
    if (Array.isArray(state.cachedAudioDevices)) {
      applyDevs(state.cachedAudioDevices);
    } else if (navigator.mediaDevices && typeof navigator.mediaDevices.enumerateDevices === "function") {
      navigator.mediaDevices.enumerateDevices().then((devs) => {
        state.cachedAudioDevices = devs;
        applyDevs(devs);
      }).catch(() => {});
    }
  }

  const CONFIGURABLE_PLUGINS = new Set([
    "shortcuts",
    "api-server",
    "equalizer",
    "scrobbler",
    "downloader",
    "synced-lyrics",
    "notifications",
    "sponsorblock",
    "crossfade",
    "video-toggle",
    "playback-speed",
    "discord",
    "quality-changer",
    "captions-selector",
    "custom-output-device",
    "sleep-timer",
    "mini-player",
    "auto-pause",
    "resume-position",
    "audio-profiles",
    "command-palette",
    "ab-loop",
    "loudness-normalization",
    "local-history",
    "quick-track-actions",
    "auto-confirm-when-paused",
    "playlist-search",
  ]);

  function renderSubConfig(plugin, pCfg, patchFn) {
    if (!pCfg.enabled) return null;

    if (plugin.id === "shortcuts") {
      const box = el("div", "pear-subconfig");
      const globalMap = pCfg.global || {};
      const localMap = pCfg.local || {};
      box.appendChild(
        createLabeledToggle("Override Media Keys", Boolean(pCfg.overrideMediaKeys), (v) => {
          patchFn({ overrideMediaKeys: v });
        })
      );
      const grid = el("div", "pear-form-grid");
      grid.appendChild(createKeyCaptureField("Global: Play / Pause", globalMap.playPause, (val) => patchFn({ global: { playPause: val } })));
      grid.appendChild(createKeyCaptureField("In-App: Play / Pause", localMap.playPause, (val) => patchFn({ local: { playPause: val } })));
      grid.appendChild(createKeyCaptureField("Global: Next Track", globalMap.next, (val) => patchFn({ global: { next: val } })));
      grid.appendChild(createKeyCaptureField("In-App: Next Track", localMap.next, (val) => patchFn({ local: { next: val } })));
      grid.appendChild(createKeyCaptureField("Global: Previous Track", globalMap.previous, (val) => patchFn({ global: { previous: val } })));
      grid.appendChild(createKeyCaptureField("In-App: Previous Track", localMap.previous, (val) => patchFn({ local: { previous: val } })));
      box.appendChild(grid);

      const errs = getRuntimeStatus().shortcutErrors || [];
      if (errs.length) {
        const warnBox = el("div", "pear-status-banner pear-status-banner--error");
        warnBox.textContent = errs.map((e) => `${e.action} (${e.accelerator}): ${e.reason}`).join("; ");
        box.appendChild(warnBox);
      }
      return box;
    }

    if (plugin.id === "api-server") {
      const box = el("div", "pear-subconfig");
      const apiStatus = getRuntimeStatus().apiServer || {};
      const banner = el(
        "div",
        "pear-status-banner " + (apiStatus.error ? "pear-status-banner--error" : "pear-status-banner--ok")
      );
      banner.id = "pear-api-status-banner";
      banner.textContent = apiStatus.error
        ? "Server error: " + apiStatus.error
        : (apiStatus.boundAddr ? "Listening on http://" + apiStatus.boundAddr : "Starting API server...");
      box.appendChild(banner);

      const grid = el("div", "pear-form-grid");
      const hostField = el("div", "pear-field");
      hostField.appendChild(el("span", "", "Hostname"));
      const hostIn = el("input", "pear-input");
      hostIn.value = pCfg.hostname || "127.0.0.1";
      hostIn.addEventListener("change", () => patchFn({ hostname: hostIn.value.trim() || "127.0.0.1" }));
      hostField.appendChild(hostIn);
      grid.appendChild(hostField);

      const portField = el("div", "pear-field");
      portField.appendChild(el("span", "", "Port"));
      const portIn = el("input", "pear-input");
      portIn.type = "number";
      portIn.value = String(pCfg.port || 26538);
      portIn.addEventListener("change", () => patchFn({ port: Number(portIn.value) || 26538 }));
      portField.appendChild(portIn);
      grid.appendChild(portField);

      const authField = el("div", "pear-field");
      authField.appendChild(el("span", "", "Auth Strategy"));
      const sel = el("select", "pear-select");
      for (const opt of ["AUTH_AT_FIRST", "NONE"]) {
        const o = el("option", "", opt);
        o.value = opt;
        if ((pCfg.authStrategy || "AUTH_AT_FIRST") === opt) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ authStrategy: sel.value }));
      authField.appendChild(sel);
      grid.appendChild(authField);
      box.appendChild(grid);

      const actionsRow = el("div", "pear-inline-row");
      const copyTokBtn = el("button", "pear-btn pear-btn--primary", "Copy Bearer Token");
      copyTokBtn.type = "button";
      copyTokBtn.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "copyApiToken", client_id: "pear-ui-client" });
      });
      const clearCliBtn = el("button", "pear-btn", "Revoke All Clients");
      clearCliBtn.type = "button";
      clearCliBtn.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "clearApiClients" });
      });
      actionsRow.appendChild(copyTokBtn);
      actionsRow.appendChild(clearCliBtn);
      box.appendChild(actionsRow);

      const clients = Array.isArray(pCfg.authorizedClients) ? pCfg.authorizedClients : [];
      if (clients.length) {
        const cliWrap = el("div", "pear-chip-list");
        for (const cid of clients) {
          const chip = el("span", "pear-chip", cid);
          const rev = el("button", "pear-chip-del", "×");
          rev.type = "button";
          rev.setAttribute("aria-label", "Revoke " + cid);
          rev.addEventListener("click", () => {
            if (state.ctrl) state.ctrl.postIpc({ type: "revokeApiClient", client_id: cid });
          });
          chip.appendChild(rev);
          cliWrap.appendChild(chip);
        }
        box.appendChild(cliWrap);
      }
      return box;
    }

    if (plugin.id === "equalizer") {
      const box = el("div", "pear-subconfig");
      const presets = window.__PEAR_EQ_PRESETS__ || { Flat: new Array(10).fill(0) };
      const freqs = ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
      const bands = Array.isArray(pCfg.bands) ? pCfg.bands.slice() : new Array(10).fill(0);
      while (bands.length < 10) bands.push(0);
      let preampDb = Number(pCfg.preampDb || 0);

      const toolbar = el("div", "pear-inline-row");
      const presetSel = el("select", "pear-select");
      const customOpt = el("option", "", "Custom");
      customOpt.value = "";
      presetSel.appendChild(customOpt);
      for (const name of Object.keys(presets)) {
        const o = el("option", "", name);
        o.value = name;
        if (pCfg.preset === name) o.selected = true;
        presetSel.appendChild(o);
      }

      const preampLabel = el("span", "pear-meta-tag", `Preamp: ${preampDb >= 0 ? "+" : ""}${preampDb} dB`);
      const preampSlider = el("input");
      preampSlider.type = "range";
      preampSlider.min = "-12";
      preampSlider.max = "12";
      preampSlider.step = "1";
      preampSlider.value = String(preampDb);
      preampSlider.style.width = "100px";
      preampSlider.setAttribute("aria-label", "Preamp gain");

      const resetBtn = el("button", "pear-btn", "Reset");
      resetBtn.type = "button";

      toolbar.appendChild(el("span", "", "Preset"));
      toolbar.appendChild(presetSel);
      toolbar.appendChild(preampLabel);
      toolbar.appendChild(preampSlider);
      toolbar.appendChild(resetBtn);
      box.appendChild(toolbar);

      const grid = el("div", "pear-eq-grid");
      const sliders = [];
      const readouts = [];
      let eqTimer = null;
      const flushEq = (presetName) => {
        if (eqTimer) {
          clearTimeout(eqTimer);
          eqTimer = null;
        }
        const patch = { bands: bands.slice(), preampDb };
        if (presetName !== undefined) patch.preset = presetName;
        patchFn(patch);
      };
      const syncLive = () => {
        if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.setEqualizerLive === "function") {
          window.__PEAR_PLUGINS__.setEqualizerLive(bands, preampDb);
        }
      };

      presetSel.addEventListener("change", () => {
        const pName = presetSel.value;
        if (pName && Array.isArray(presets[pName])) {
          for (let i = 0; i < 10; i++) {
            bands[i] = presets[pName][i];
            if (sliders[i]) sliders[i].value = String(bands[i]);
            if (readouts[i]) readouts[i].textContent = (bands[i] > 0 ? "+" : "") + bands[i];
          }
          syncLive();
          flushEq(pName);
        }
      });

      resetBtn.addEventListener("click", () => {
        preampDb = 0;
        preampSlider.value = "0";
        preampLabel.textContent = "Preamp: +0 dB";
        presetSel.value = "Flat";
        for (let i = 0; i < 10; i++) {
          bands[i] = 0;
          if (sliders[i]) sliders[i].value = "0";
          if (readouts[i]) readouts[i].textContent = "0";
        }
        syncLive();
        flushEq("Flat");
      });

      preampSlider.addEventListener("input", () => {
        preampDb = Number(preampSlider.value);
        preampLabel.textContent = `Preamp: ${preampDb >= 0 ? "+" : ""}${preampDb} dB`;
        syncLive();
        clearTimeout(eqTimer);
        eqTimer = setTimeout(() => flushEq(undefined), 180);
      });
      preampSlider.addEventListener("change", () => flushEq(undefined));

      freqs.forEach((label, idx) => {
        const col = el("div", "pear-eq-band");
        const valSpan = el("span", "pear-eq-val", (bands[idx] > 0 ? "+" : "") + String(bands[idx] || 0));
        const slider = el("input");
        slider.type = "range";
        slider.min = "-12";
        slider.max = "12";
        slider.step = "1";
        slider.value = String(bands[idx] || 0);
        slider.setAttribute("aria-label", label + " Hz");
        slider.addEventListener("input", () => {
          bands[idx] = Number(slider.value);
          valSpan.textContent = (bands[idx] > 0 ? "+" : "") + String(bands[idx]);
          presetSel.value = "";
          syncLive();
          clearTimeout(eqTimer);
          eqTimer = setTimeout(() => flushEq(""), 180);
        });
        slider.addEventListener("change", () => flushEq(""));
        sliders.push(slider);
        readouts.push(valSpan);
        col.appendChild(valSpan);
        col.appendChild(slider);
        col.appendChild(el("span", "", label));
        grid.appendChild(col);
      });
      box.appendChild(grid);
      return box;
    }

    if (plugin.id === "scrobbler") {
      const box = el("div", "pear-subconfig");
      const lfm = (pCfg.scrobblers && pCfg.scrobblers.lastfm) || {};
      const lb = (pCfg.scrobblers && pCfg.scrobblers.listenbrainz) || {};

      const lastScrobble = getRuntimeStatus().lastScrobble;
      if (lastScrobble && lastScrobble.message) {
        box.appendChild(
          el(
            "div",
            "pear-status-banner " + (lastScrobble.ok ? "pear-status-banner--ok" : "pear-status-banner--error"),
            "Last scrobble: " + lastScrobble.message
          )
        );
      }

      const pctField = el("div", "pear-field");
      const pctVal = Number(pCfg.scrobblePercentage || 50);
      const pctLbl = el("span", "", `Scrobble Threshold: ${pctVal}%`);
      const pctIn = el("input");
      pctIn.type = "range";
      pctIn.min = "10";
      pctIn.max = "100";
      pctIn.step = "5";
      pctIn.value = String(pctVal);
      pctIn.addEventListener("input", () => {
        pctLbl.textContent = `Scrobble Threshold: ${pctIn.value}%`;
      });
      pctIn.addEventListener("change", () => patchFn({ scrobblePercentage: Number(pctIn.value) || 50 }));
      pctField.appendChild(pctLbl);
      pctField.appendChild(pctIn);
      box.appendChild(pctField);

      box.appendChild(createLabeledToggle("Scrobble non-music / podcasts", Boolean(pCfg.scrobbleOtherMedia), (v) => patchFn({ scrobbleOtherMedia: v })));
      box.appendChild(createLabeledToggle("Clean alternative titles", pCfg.alternativeTitles !== false, (v) => patchFn({ alternativeTitles: v })));
      box.appendChild(createLabeledToggle("Last.fm Enabled", Boolean(lfm.enabled), (v) => patchFn({ scrobblers: { lastfm: { enabled: v } } })));

      const lfmGrid = el("div", "pear-form-grid");
      const apiKeyField = el("div", "pear-field");
      apiKeyField.appendChild(el("span", "", "Last.fm API Key"));
      const apiKeyIn = el("input", "pear-input");
      apiKeyIn.placeholder = "Paste Last.fm API key";
      apiKeyIn.value = lfm.apiKey || "";
      apiKeyIn.addEventListener("change", () => patchFn({ scrobblers: { lastfm: { apiKey: apiKeyIn.value.trim() } } }));
      apiKeyField.appendChild(apiKeyIn);
      lfmGrid.appendChild(apiKeyField);

      const secretField = el("div", "pear-field");
      secretField.appendChild(el("span", "", "Last.fm API Secret"));
      const secretIn = el("input", "pear-input");
      secretIn.type = "password";
      secretIn.placeholder = lfm.hasSecret ? "Configured (type to replace)" : "Paste Last.fm API secret";
      secretIn.addEventListener("change", () => {
        const val = secretIn.value.trim();
        if (val) patchFn({ scrobblers: { lastfm: { secret: val } } });
      });
      secretField.appendChild(secretIn);
      lfmGrid.appendChild(secretField);

      const lfmUrlField = el("div", "pear-field");
      lfmUrlField.appendChild(el("span", "", "Last.fm API Root (Custom / Libre.fm)"));
      const lfmUrlIn = el("input", "pear-input");
      lfmUrlIn.value = lfm.apiRoot || "https://ws.audioscrobbler.com/2.0/";
      lfmUrlIn.addEventListener("change", () => {
        patchFn({ scrobblers: { lastfm: { apiRoot: lfmUrlIn.value.trim() || "https://ws.audioscrobbler.com/2.0/" } } });
      });
      lfmUrlField.appendChild(lfmUrlIn);
      lfmGrid.appendChild(lfmUrlField);

      const skField = el("div", "pear-field");
      skField.appendChild(el("span", "", "Last.fm Session Key (manual fallback)"));
      const skIn = el("input", "pear-input");
      skIn.type = "password";
      skIn.placeholder = lfm.hasSessionKey ? "Configured (type to replace)" : "Paste Last.fm session key";
      skIn.addEventListener("change", () => {
        const val = skIn.value.trim();
        if (val) patchFn({ scrobblers: { lastfm: { sessionKey: val } } });
      });
      skField.appendChild(skIn);
      lfmGrid.appendChild(skField);
      box.appendChild(lfmGrid);

      const oauthRow = el("div", "pear-inline-row");
      const startAuthBtn = el("button", "pear-btn pear-btn--primary", "Connect Last.fm");
      startAuthBtn.type = "button";
      startAuthBtn.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "lastFmStartAuth" });
      });
      const finishAuthBtn = el("button", "pear-btn", "Complete Auth");
      finishAuthBtn.type = "button";
      finishAuthBtn.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "lastFmFinishAuth" });
      });
      const skBadge = el("span", "pear-meta-tag", lfm.hasSessionKey ? "Connected" : "Not connected");
      oauthRow.appendChild(startAuthBtn);
      oauthRow.appendChild(finishAuthBtn);
      oauthRow.appendChild(skBadge);
      box.appendChild(oauthRow);

      box.appendChild(createLabeledToggle("ListenBrainz Enabled", Boolean(lb.enabled), (v) => patchFn({ scrobblers: { listenbrainz: { enabled: v } } })));
      const lbGrid = el("div", "pear-form-grid");
      const lbField = el("div", "pear-field");
      lbField.appendChild(el("span", "", "ListenBrainz Token"));
      const lbIn = el("input", "pear-input");
      lbIn.type = "password";
      lbIn.placeholder = lb.hasToken ? "Configured (type to replace)" : "Paste user token";
      lbIn.addEventListener("change", () => {
        const val = lbIn.value.trim();
        if (val) patchFn({ scrobblers: { listenbrainz: { enabled: true, token: val } } });
      });
      lbField.appendChild(lbIn);
      lbGrid.appendChild(lbField);

      const lbUrlField = el("div", "pear-field");
      lbUrlField.appendChild(el("span", "", "ListenBrainz API URL (Custom / Maloja)"));
      const lbUrlIn = el("input", "pear-input");
      lbUrlIn.value = lb.apiRoot || "https://api.listenbrainz.org/1/submit-listens";
      lbUrlIn.addEventListener("change", () => {
        patchFn({ scrobblers: { listenbrainz: { apiRoot: lbUrlIn.value.trim() || "https://api.listenbrainz.org/1/submit-listens" } } });
      });
      lbUrlField.appendChild(lbUrlIn);
      lbGrid.appendChild(lbUrlField);
      box.appendChild(lbGrid);
      return box;
    }

    if (plugin.id === "downloader") {
      const box = el("div", "pear-subconfig");
      const grid = el("div", "pear-form-grid");

      const fmtField = el("div", "pear-field");
      fmtField.appendChild(el("span", "", "Audio Format"));
      const sel = el("select", "pear-select");
      for (const fmt of ["mp3", "opus", "m4a", "flac", "wav"]) {
        const o = el("option", "", fmt.toUpperCase());
        o.value = fmt;
        if ((pCfg.format || "mp3") === fmt) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ format: sel.value }));
      fmtField.appendChild(sel);
      grid.appendChild(fmtField);

      const qualField = el("div", "pear-field");
      qualField.appendChild(el("span", "", "Audio Quality"));
      const qSel = el("select", "pear-select");
      for (const [val, lbl] of [["0", "Best (0)"], ["320K", "320 kbps"], ["192K", "192 kbps"], ["128K", "128 kbps"]]) {
        const o = el("option", "", lbl);
        o.value = val;
        if ((pCfg.audioQuality || "0") === val) o.selected = true;
        qSel.appendChild(o);
      }
      qSel.addEventListener("change", () => patchFn({ audioQuality: qSel.value }));
      qualField.appendChild(qSel);
      grid.appendChild(qualField);

      const tplField = el("div", "pear-field");
      tplField.appendChild(el("span", "", "Filename Template"));
      const tplIn = el("input", "pear-input");
      tplIn.placeholder = "{artist} - {title}";
      tplIn.value = pCfg.template || "{artist} - {title}";
      tplIn.addEventListener("change", () => patchFn({ template: tplIn.value.trim() || "{artist} - {title}" }));
      tplField.appendChild(tplIn);
      grid.appendChild(tplField);
      box.appendChild(grid);

      const dirField = el("div", "pear-field");
      dirField.appendChild(el("span", "", "Download Folder"));
      const dirRow = el("div", "pear-inline-row");
      const dirIn = el("input", "pear-input");
      dirIn.style.flex = "1";
      dirIn.value = pCfg.downloadFolder || "";
      dirIn.addEventListener("change", () => patchFn({ downloadFolder: dirIn.value.trim() }));
      const browseBtn = el("button", "pear-btn", "Browse...");
      browseBtn.type = "button";
      browseBtn.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "pickDownloadFolder" });
      });
      dirRow.appendChild(dirIn);
      dirRow.appendChild(browseBtn);
      dirField.appendChild(dirRow);
      box.appendChild(dirField);
      return box;
    }

    if (plugin.id === "synced-lyrics") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Show time codes [mm:ss]", Boolean(pCfg.showTimeCodes), (v) => patchFn({ showTimeCodes: v })));
      box.appendChild(createLabeledToggle("Precise timing", pCfg.preciseTiming !== false, (v) => patchFn({ preciseTiming: v })));
      box.appendChild(createLabeledToggle("Show plain lyrics fallback", pCfg.showLyricsEvenIfInexact !== false, (v) => patchFn({ showLyricsEvenIfInexact: v })));
      const apiField = el("div", "pear-field");
      apiField.appendChild(el("span", "", "LRCLIB API URL"));
      const apiIn = el("input", "pear-input");
      apiIn.value = pCfg.apiURL || "https://lrclib.net";
      apiIn.addEventListener("change", () => patchFn({ apiURL: apiIn.value.trim() || "https://lrclib.net" }));
      apiField.appendChild(apiIn);
      box.appendChild(apiField);
      return box;
    }

    if (plugin.id === "notifications") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Hide when window is focused", pCfg.hideWhenFocused !== false, (v) => patchFn({ hideWhenFocused: v })));
      box.appendChild(createLabeledToggle("Notify on unpause", Boolean(pCfg.unpauseNotification), (v) => patchFn({ unpauseNotification: v })));
      box.appendChild(createLabeledToggle("Compact Next button (>>)", Boolean(pCfg.hideButtonText), (v) => patchFn({ hideButtonText: v })));
      const urgField = el("div", "pear-field");
      urgField.appendChild(el("span", "", "Urgency / Sound"));
      const sel = el("select", "pear-select");
      for (const [val, lbl] of [["normal", "Normal"], ["low", "Silent (Low)"], ["high", "High"]]) {
        const o = el("option", "", lbl);
        o.value = val;
        if ((pCfg.urgency || "normal") === val) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ urgency: sel.value }));
      urgField.appendChild(sel);
      box.appendChild(urgField);
      return box;
    }

    if (plugin.id === "sponsorblock") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Auto-skip segments", pCfg.autoSkip !== false, (v) => patchFn({ autoSkip: v })));
      box.appendChild(createLabeledToggle("Show skip toast with Undo", pCfg.showSkipToast !== false, (v) => patchFn({ showSkipToast: v })));
      const allCats = ["sponsor", "intro", "outro", "interaction", "selfpromo", "music_offtopic", "preview"];
      const activeCats = Array.isArray(pCfg.categories)
        ? pCfg.categories.slice()
        : ["sponsor", "intro", "outro", "interaction", "selfpromo", "music_offtopic"];
      const catWrap = el("div", "pear-chip-list");
      for (const cat of allCats) {
        const lbl = el("label", "pear-check-chip");
        const cb = el("input");
        cb.type = "checkbox";
        cb.checked = activeCats.includes(cat);
        cb.addEventListener("change", () => {
          const next = allCats.filter((c) => (c === cat ? cb.checked : activeCats.includes(c)));
          activeCats.length = 0;
          activeCats.push(...next);
          patchFn({ categories: next });
        });
        lbl.appendChild(cb);
        lbl.appendChild(el("span", "", cat));
        catWrap.appendChild(lbl);
      }
      box.appendChild(catWrap);

      const apiField = el("div", "pear-field");
      apiField.appendChild(el("span", "", "SponsorBlock API URL"));
      const apiIn = el("input", "pear-input");
      apiIn.value = pCfg.apiURL || "https://sponsor.ajay.app";
      apiIn.addEventListener("change", () => patchFn({ apiURL: apiIn.value.trim() || "https://sponsor.ajay.app" }));
      apiField.appendChild(apiIn);
      box.appendChild(apiField);
      return box;
    }

    if (plugin.id === "crossfade") {
      const box = el("div", "pear-subconfig");
      const grid = el("div", "pear-form-grid");
      const outMs = Number(pCfg.fadeOutMs ?? 1500);
      const inMs = Number(pCfg.fadeInMs ?? 1500);

      const outField = el("div", "pear-field");
      const outLbl = el("span", "", `Fade Out: ${(outMs / 1000).toFixed(1)}s`);
      const outIn = el("input");
      outIn.type = "range";
      outIn.min = "0";
      outIn.max = "6000";
      outIn.step = "250";
      outIn.value = String(outMs);
      outIn.addEventListener("input", () => { outLbl.textContent = `Fade Out: ${(Number(outIn.value) / 1000).toFixed(1)}s`; });
      outIn.addEventListener("change", () => patchFn({ fadeOutMs: Number(outIn.value) }));
      outField.appendChild(outLbl);
      outField.appendChild(outIn);
      grid.appendChild(outField);

      const inField = el("div", "pear-field");
      const inLbl = el("span", "", `Fade In: ${(inMs / 1000).toFixed(1)}s`);
      const inIn = el("input");
      inIn.type = "range";
      inIn.min = "250";
      inIn.max = "6000";
      inIn.step = "250";
      inIn.value = String(inMs);
      inIn.addEventListener("input", () => { inLbl.textContent = `Fade In: ${(Number(inIn.value) / 1000).toFixed(1)}s`; });
      inIn.addEventListener("change", () => patchFn({ fadeInMs: Number(inIn.value) }));
      inField.appendChild(inLbl);
      inField.appendChild(inIn);
      grid.appendChild(inField);
      box.appendChild(grid);
      return box;
    }

    if (plugin.id === "playback-speed") {
      const box = el("div", "pear-subconfig");
      const rate = Number(pCfg.playbackSpeed || 1.0);
      const rateField = el("div", "pear-field");
      const rateLbl = el("span", "", `Speed: ${rate.toFixed(2)}x`);
      const rateIn = el("input");
      rateIn.type = "range";
      rateIn.min = "0.25";
      rateIn.max = "2.0";
      rateIn.step = "0.05";
      rateIn.value = String(rate);
      rateIn.addEventListener("input", () => {
        rateLbl.textContent = `Speed: ${Number(rateIn.value).toFixed(2)}x`;
      });
      rateIn.addEventListener("change", () => patchFn({ playbackSpeed: Number(rateIn.value) || 1.0 }));
      rateField.appendChild(rateLbl);
      rateField.appendChild(rateIn);
      box.appendChild(rateField);
      box.appendChild(createLabeledToggle("Varispeed (link pitch to playback speed)", Boolean(pCfg.varispeed), (v) => patchFn({ varispeed: v })));
      return box;
    }

    if (plugin.id === "video-toggle") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Hide Video Player", Boolean(pCfg.hideVideo), (v) => patchFn({ hideVideo: v })));
      box.appendChild(createLabeledToggle("Prefer Song mode tab when available", pCfg.forceSongMode !== false, (v) => patchFn({ forceSongMode: v })));
      box.appendChild(createLabeledToggle("Reduce video quality when hidden", pCfg.reduceQualityWhenHidden !== false, (v) => patchFn({ reduceQualityWhenHidden: v })));
      return box;
    }

    if (plugin.id === "discord") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Hide Duration Left", Boolean(pCfg.hideDurationLeft), (v) => patchFn({ hideDurationLeft: v })));
      box.appendChild(createLabeledToggle("Hide GitHub Button", Boolean(pCfg.hideGitHubButton), (v) => patchFn({ hideGitHubButton: v })));
      box.appendChild(createLabeledToggle("Clear status when paused (timeout)", pCfg.activityTimeoutEnabled !== false, (v) => patchFn({ activityTimeoutEnabled: v })));
      return box;
    }

    if (plugin.id === "quality-changer") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", "Preferred Quality"));
      const sel = el("select", "pear-select");
      for (const q of ["highres", "hd1080", "hd720", "large", "medium", "small"]) {
        const o = el("option", "", q);
        o.value = q;
        if ((pCfg.quality || "hd1080") === q) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ quality: sel.value }));
      field.appendChild(sel);
      box.appendChild(field);
      return box;
    }

    if (plugin.id === "captions-selector") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Disable Captions", Boolean(pCfg.disableCaptions), (v) => patchFn({ disableCaptions: v })));
      const langField = el("div", "pear-field");
      langField.appendChild(el("span", "", "Preferred Language (e.g. en, ru)"));
      const langIn = el("input", "pear-input");
      langIn.value = pCfg.language || "";
      langIn.addEventListener("change", () => patchFn({ language: langIn.value.trim() }));
      langField.appendChild(langIn);
      box.appendChild(langField);
      return box;
    }

    if (plugin.id === "custom-output-device") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", "Audio Output Device"));
      const sel = el("select", "pear-select");
      const defOpt = el("option", "", "System Default");
      defOpt.value = "";
      sel.appendChild(defOpt);
      populateAudioDevicesInto(sel, pCfg.sinkId);
      sel.addEventListener("change", () => patchFn({ sinkId: sel.value }));
      field.appendChild(sel);
      box.appendChild(field);
      return box;
    }

    if (plugin.id === "sleep-timer") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Fade out last 10 seconds", pCfg.fadeOut !== false, (v) => patchFn({ fadeOut: v })));
      const row = el("div", "pear-inline-row");
      for (const m of [15, 30, 60]) {
        const b = el("button", "pear-btn", `Start ${m}m`);
        b.type = "button";
        b.addEventListener("click", () => { if (window.__PEAR_SLEEP_TIMER__) window.__PEAR_SLEEP_TIMER__.start(m); });
        row.appendChild(b);
      }
      const endBtn = el("button", "pear-btn", "End of Track");
      endBtn.type = "button";
      endBtn.addEventListener("click", () => { if (window.__PEAR_SLEEP_TIMER__) window.__PEAR_SLEEP_TIMER__.endOfTrack(); });
      const stopBtn = el("button", "pear-btn", "Cancel");
      stopBtn.type = "button";
      stopBtn.addEventListener("click", () => { if (window.__PEAR_SLEEP_TIMER__) window.__PEAR_SLEEP_TIMER__.cancel(); });
      row.appendChild(endBtn);
      row.appendChild(stopBtn);
      box.appendChild(row);
      return box;
    }

    if (plugin.id === "mini-player") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Always on top in Mini Player", pCfg.alwaysOnTop !== false, (v) => patchFn({ alwaysOnTop: v })));
      const btn = el("button", "pear-btn pear-btn--primary", "Toggle Mini Player");
      btn.type = "button";
      btn.addEventListener("click", () => {
        const cur = Boolean(getRuntimeStatus().miniPlayerActive);
        if (state.ctrl) state.ctrl.postIpc({ type: "setMiniPlayer", enabled: !cur });
      });
      box.appendChild(btn);
      return box;
    }

    if (plugin.id === "auto-pause") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Pause on Windows lock / sleep", pCfg.pauseOnLock !== false, (v) => patchFn({ pauseOnLock: v })));
      box.appendChild(createLabeledToggle("Resume when unlocked", Boolean(pCfg.resumeOnUnlock), (v) => patchFn({ resumeOnUnlock: v })));
      box.appendChild(createLabeledToggle("Pause when microphone is active (calls)", pCfg.pauseOnMicActive !== false, (v) => patchFn({ pauseOnMicActive: v })));
      box.appendChild(createLabeledToggle("Resume when microphone becomes idle", Boolean(pCfg.resumeOnMicIdle), (v) => patchFn({ resumeOnMicIdle: v })));
      return box;
    }

    if (plugin.id === "resume-position") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Auto-seek on track load", pCfg.autoSeek !== false, (v) => patchFn({ autoSeek: v })));
      const minField = el("div", "pear-field");
      minField.appendChild(el("span", "", "Min Track Duration (sec)"));
      const minIn = el("input", "pear-input");
      minIn.type = "number";
      minIn.value = String(pCfg.minDurationSecs || 300);
      minIn.addEventListener("change", () => patchFn({ minDurationSecs: Math.max(30, Number(minIn.value) || 300) }));
      minField.appendChild(minIn);
      box.appendChild(minField);
      const clrBtn = el("button", "pear-btn", "Clear Saved Positions");
      clrBtn.type = "button";
      clrBtn.addEventListener("click", () => {
        try { localStorage.removeItem("pear_resume_positions_v1"); } catch (_) {}
        if (state.ctrl) state.ctrl.showToast("Saved playback positions cleared", 2000);
      });
      box.appendChild(clrBtn);
      return box;
    }

    if (plugin.id === "audio-profiles") {
      const box = el("div", "pear-subconfig");
      const presets = window.__PEAR_EQ_PRESETS__ || { Flat: new Array(10).fill(0) };
      const profiles = pCfg.profiles && typeof pCfg.profiles === "object" ? Object.assign({}, pCfg.profiles) : {};

      const devSel = el("select", "pear-select");
      const defOpt = el("option", "", "System Default");
      defOpt.value = "default";
      devSel.appendChild(defOpt);
      populateAudioDevicesInto(devSel, "");

      const preSel = el("select", "pear-select");
      for (const name of Object.keys(presets)) {
        const o = el("option", "", name);
        o.value = name;
        preSel.appendChild(o);
      }

      const volIn = el("input", "pear-input");
      volIn.type = "number";
      volIn.placeholder = "Vol % (opt)";
      volIn.style.maxWidth = "110px";

      const saveBtn = el("button", "pear-btn pear-btn--primary", "Save Profile");
      saveBtn.type = "button";
      saveBtn.addEventListener("click", () => {
        const sid = devSel.value || "default";
        const label = devSel.options[devSel.selectedIndex] ? devSel.options[devSel.selectedIndex].text : sid;
        const entry = { label, preset: preSel.value, bands: presets[preSel.value] || [] };
        if (volIn.value.trim() !== "") entry.volume = Math.max(0, Math.min(100, Number(volIn.value)));
        profiles[sid] = entry;
        patchFn({ profiles });
        renderBody();
      });

      const formRow = el("div", "pear-inline-row");
      formRow.appendChild(devSel);
      formRow.appendChild(preSel);
      formRow.appendChild(volIn);
      formRow.appendChild(saveBtn);
      box.appendChild(formRow);

      const entries = Object.entries(profiles);
      if (!entries.length) {
        box.appendChild(el("div", "pear-card-desc", "No device profiles saved yet."));
      } else {
        const list = el("div", "pear-chip-list");
        for (const [sid, prof] of entries) {
          const volTxt = typeof prof.volume === "number" ? `, ${prof.volume}%` : "";
          const chip = el("span", "pear-chip", `${prof.label || sid}: ${prof.preset}${volTxt}`);
          const del = el("button", "pear-chip-del", "×");
          del.type = "button";
          del.setAttribute("aria-label", "Remove profile");
          del.addEventListener("click", () => {
            delete profiles[sid];
            patchFn({ profiles });
            renderBody();
          });
          chip.appendChild(del);
          list.appendChild(chip);
        }
        box.appendChild(list);
      }
      return box;
    }

    if (plugin.id === "command-palette") {
      const box = el("div", "pear-subconfig");
      const btn = el("button", "pear-btn pear-btn--primary", "Open Command Palette (Ctrl+K)");
      btn.type = "button";
      btn.addEventListener("click", () => {
        window.__PEAR_SETTINGS__.close();
        if (window.__PEAR_COMMAND_PALETTE__) window.__PEAR_COMMAND_PALETTE__.open();
      });
      box.appendChild(btn);
      return box;
    }

    if (plugin.id === "ab-loop") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Clear A-B loop on track change", pCfg.clearOnTrackChange !== false, (v) => patchFn({ clearOnTrackChange: v })));
      const clrBtn = el("button", "pear-btn", "Clear All Bookmarks");
      clrBtn.type = "button";
      clrBtn.addEventListener("click", () => {
        try { localStorage.removeItem("pear_bookmarks_v1"); } catch (_) {}
        if (state.ctrl) state.ctrl.showToast("All track bookmarks cleared", 2000);
      });
      box.appendChild(clrBtn);
      return box;
    }

    if (plugin.id === "loudness-normalization") {
      const box = el("div", "pear-subconfig");
      const grid = el("div", "pear-form-grid");
      const tgtField = el("div", "pear-field");
      tgtField.appendChild(el("span", "", "Target Loudness"));
      const sel = el("select", "pear-select");
      for (const [val, lbl] of [[-16, "-16 LUFS (Quiet)"], [-14, "-14 LUFS (Balanced)"], [-11, "-11 LUFS (Loud)"]]) {
        const o = el("option", "", lbl);
        o.value = String(val);
        if (Number(pCfg.targetLufs || -14) === val) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ targetLufs: Number(sel.value) }));
      tgtField.appendChild(sel);
      grid.appendChild(tgtField);

      const boostField = el("div", "pear-field");
      const boostVal = Number(pCfg.maxBoostDb ?? 6);
      const boostLbl = el("span", "", `Max Boost: +${boostVal} dB`);
      const boostIn = el("input");
      boostIn.type = "range";
      boostIn.min = "0";
      boostIn.max = "12";
      boostIn.step = "1";
      boostIn.value = String(boostVal);
      boostIn.addEventListener("input", () => { boostLbl.textContent = `Max Boost: +${boostIn.value} dB`; });
      boostIn.addEventListener("change", () => patchFn({ maxBoostDb: Number(boostIn.value) }));
      boostField.appendChild(boostLbl);
      boostField.appendChild(boostIn);
      grid.appendChild(boostField);
      box.appendChild(grid);
      return box;
    }

    if (plugin.id === "local-history") {
      const box = el("div", "pear-subconfig");
      const minField = el("div", "pear-field");
      minField.appendChild(el("span", "", "Min Play Time (sec)"));
      const minIn = el("input", "pear-input");
      minIn.type = "number";
      minIn.value = String(pCfg.minPlaySecs || 20);
      minIn.addEventListener("change", () => patchFn({ minPlaySecs: Math.max(5, Number(minIn.value) || 20) }));
      minField.appendChild(minIn);
      box.appendChild(minField);

      const tools = el("div", "pear-inline-row");
      const filterIn = el("input", "pear-input");
      filterIn.style.flex = "1";
      filterIn.placeholder = "Filter history...";
      filterIn.addEventListener("input", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "requestHistory", query: filterIn.value, limit: 80 });
      });
      for (const fmt of ["json", "csv", "m3u"]) {
        const expBtn = el("button", "pear-btn", "Export " + fmt.toUpperCase());
        expBtn.type = "button";
        expBtn.addEventListener("click", () => {
          if (state.ctrl) state.ctrl.postIpc({ type: "exportHistory", format: fmt });
        });
        tools.appendChild(expBtn);
      }
      const clrBtn = el("button", "pear-btn", "Clear");
      clrBtn.type = "button";
      clrBtn.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "clearHistory" });
      });
      tools.appendChild(filterIn);
      tools.appendChild(clrBtn);
      box.appendChild(tools);

      const histList = el("div", "pear-history-list");
      histList.id = "pear-history-list";
      renderHistoryListInto(histList, getRuntimeStatus().history);
      box.appendChild(histList);

      if (state.ctrl) {
        state.ctrl.postIpc({ type: "requestHistory", query: "", limit: 80 });
      }
      return box;
    }

    if (plugin.id === "quick-track-actions") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", "Copy Format Template"));
      const input = el("input", "pear-input");
      input.value = pCfg.copyTemplate || "{artist} - {title}";
      input.addEventListener("change", () => patchFn({ copyTemplate: input.value || "{artist} - {title}" }));
      field.appendChild(input);
      box.appendChild(field);
      box.appendChild(createLabeledToggle("Strip 'music.' from copied URLs", Boolean(pCfg.stripMusicSubdomain), (v) => patchFn({ stripMusicSubdomain: v })));
      return box;
    }

    if (plugin.id === "auto-confirm-when-paused") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle("Show toast when dialog is auto-confirmed", Boolean(pCfg.showToast), (v) => patchFn({ showToast: v })));
      return box;
    }

    if (plugin.id === "playlist-search") {
      const box = el("div", "pear-subconfig");
      box.appendChild(el("div", "pear-card-desc", "Adds a live filter bar to playlist and Liked Music shelves."));
      return box;
    }

    return null;
  }

  function renderHistoryListInto(container, payload) {
    if (!container) return;
    clearChildren(container);
    const entries = (payload && Array.isArray(payload.entries)) ? payload.entries : [];
    if (!entries.length) {
      container.appendChild(el("div", "pear-card-desc", "No tracks recorded yet."));
      return;
    }
    for (const item of entries) {
      const row = el("button", "pear-history-row");
      row.type = "button";
      row.appendChild(el("span", "pear-history-title", `${item.artist} - ${item.title}`));
      const dt = item.playedAtUnix ? new Date(item.playedAtUnix * 1000).toLocaleString() : "";
      row.appendChild(el("span", "pear-meta-tag", dt));
      row.addEventListener("click", () => {
        if (state.ctrl && item.url) {
          state.ctrl.navigate(item.url);
          window.__PEAR_SETTINGS__.close();
        }
      });
      container.appendChild(row);
    }
  }

  function updateCategoryCounts() {
    if (!state.overlay) return;
    const catalog = (state.bootstrap && state.bootstrap.catalog) || [];
    const pluginsCfg = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.plugins) || {};
    const counts = {
      all: catalog.length,
      enabled: 0,
      "core-ui": 0,
      "audio-playback": 0,
      integrations: 0,
      "privacy-performance": 0,
    };
    for (const p of catalog) {
      if (pluginsCfg[p.id] && pluginsCfg[p.id].enabled) counts.enabled++;
      if (Object.prototype.hasOwnProperty.call(counts, p.category)) counts[p.category]++;
    }
    state.overlay.querySelectorAll(".pear-cat-btn").forEach((btn) => {
      const cat = btn.getAttribute("data-cat");
      const badge = btn.querySelector(".pear-cat-count");
      if (badge && Object.prototype.hasOwnProperty.call(counts, cat)) {
        badge.textContent = String(counts[cat]);
      }
      btn.classList.toggle("active", state.activeTab === "plugins" && state.category === cat);
    });
  }

  function renderPluginsTab(body) {
    const catalog = (state.bootstrap && state.bootstrap.catalog) || [];
    const pluginsCfg = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.plugins) || {};
    const q = state.search.trim().toLowerCase();

    const filtered = catalog.filter((plugin) => {
      const enabled = Boolean(pluginsCfg[plugin.id] && pluginsCfg[plugin.id].enabled);
      if (state.category === "enabled" && !enabled) return false;
      if (state.category !== "all" && state.category !== "enabled" && plugin.category !== state.category) return false;
      if (q && !plugin.name.toLowerCase().includes(q) && !plugin.description.toLowerCase().includes(q) && !plugin.id.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });

    const countEl = state.overlay && state.overlay.querySelector(".pear-header-count");
    if (countEl) {
      countEl.textContent = filtered.length === catalog.length ? `${catalog.length}` : `${filtered.length} / ${catalog.length}`;
    }

    if (!filtered.length) {
      const empty = el("div", "pear-empty-state");
      empty.appendChild(el("div", "", "No plugins match the current filter."));
      const resetBtn = el("button", "pear-btn", "Reset filters");
      resetBtn.type = "button";
      resetBtn.addEventListener("click", () => {
        state.search = "";
        state.category = "all";
        const sIn = state.overlay && state.overlay.querySelector(".pear-search-input");
        if (sIn) sIn.value = "";
        renderBody();
      });
      empty.appendChild(resetBtn);
      body.appendChild(empty);
      return;
    }

    const listBox = el("div", "pear-plugin-list");
    for (const plugin of filtered) {
      const pCfg = pluginsCfg[plugin.id] || {};
      const enabled = Boolean(pCfg.enabled);
      const hasConfig = CONFIGURABLE_PLUGINS.has(plugin.id);
      const isExpanded = enabled && state.expandedPlugins.has(plugin.id);

      const card = el("div", "pear-card");
      const row = el("div", "pear-card-row");

      const main = el("div", "pear-card-main");
      main.appendChild(el("span", "pear-status-dot" + (enabled ? " on" : "")));
      const info = el("div", "pear-card-info");
      const titleLine = el("div", "pear-card-title", plugin.name);
      if (plugin.runtime !== "frontend") {
        titleLine.appendChild(el("span", "pear-runtime-note", plugin.runtime));
      }
      info.appendChild(titleLine);
      info.appendChild(el("div", "pear-card-desc", plugin.description));
      main.appendChild(info);

      const actions = el("div", "pear-card-actions");
      if (enabled && hasConfig) {
        const cfgBtn = el("button", "pear-cfg-btn");
        cfgBtn.type = "button";
        cfgBtn.setAttribute("aria-expanded", String(isExpanded));
        cfgBtn.appendChild(el("span", "", "Configure"));
        cfgBtn.appendChild(createSvgIcon(ICONS.chevron, "pear-cfg-chevron"));
        cfgBtn.addEventListener("click", () => {
          if (state.expandedPlugins.has(plugin.id)) state.expandedPlugins.delete(plugin.id);
          else state.expandedPlugins.add(plugin.id);
          renderBody();
        });
        actions.appendChild(cfgBtn);
      }

      const toggle = createToggle(enabled, (next) => {
        if (!state.bootstrap.config.plugins[plugin.id]) state.bootstrap.config.plugins[plugin.id] = {};
        state.bootstrap.config.plugins[plugin.id].enabled = next;
        if (next && hasConfig) state.expandedPlugins.add(plugin.id);
        else state.expandedPlugins.delete(plugin.id);
        if (state.ctrl) {
          state.ctrl.postIpc({ type: "setPluginEnabled", plugin_id: plugin.id, enabled: next });
        }
        renderBody();
      }, "Toggle " + plugin.name);
      actions.appendChild(toggle);

      row.appendChild(main);
      row.appendChild(actions);
      card.appendChild(row);

      if (isExpanded) {
        const sub = renderSubConfig(plugin, pCfg, (patch) => {
          Object.assign(state.bootstrap.config.plugins[plugin.id], patch);
          if (state.ctrl) {
            state.ctrl.postIpc({ type: "updatePluginConfig", plugin_id: plugin.id, patch });
          }
        });
        if (sub) card.appendChild(sub);
      }

      listBox.appendChild(card);
    }
    body.appendChild(listBox);
  }

  function renderOptionGroup(body, heading, rows) {
    body.appendChild(el("div", "pear-section-heading", heading));
    const list = el("div", "pear-section-list");
    for (const r of rows) list.appendChild(r);
    body.appendChild(list);
  }

  function renderOptionsTab(body) {
    const opts = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.options) || {};

    const makeBoolCard = (key, title, desc, customGet, customSet) => {
      const card = el("div", "pear-card");
      const row = el("div", "pear-card-row");
      const info = el("div", "pear-card-info");
      info.appendChild(el("div", "pear-card-title", title));
      info.appendChild(el("div", "pear-card-desc", desc));
      const checked = customGet ? customGet(opts) : Boolean(opts[key]);
      row.appendChild(info);
      row.appendChild(
        createToggle(checked, (next) => {
          if (customSet) {
            customSet(opts, next);
          } else {
            opts[key] = next;
            if (state.ctrl) state.ctrl.postIpc({ type: "setAppOption", key, value: next });
          }
        }, title)
      );
      card.appendChild(row);
      return card;
    };

    const makeSelectCard = (key, title, desc, choices) => {
      const card = el("div", "pear-card");
      const row = el("div", "pear-card-row");
      const info = el("div", "pear-card-info");
      info.appendChild(el("div", "pear-card-title", title));
      info.appendChild(el("div", "pear-card-desc", desc));
      const sel = el("select", "pear-select");
      const curVal = opts[key] || "";
      for (const [val, label] of choices) {
        const o = el("option", "", label);
        o.value = val;
        if (curVal === val) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => {
        const nextVal = key === "language" && !sel.value ? null : sel.value;
        opts[key] = nextVal;
        if (state.ctrl) state.ctrl.postIpc({ type: "setAppOption", key, value: nextVal });
      });
      row.appendChild(info);
      row.appendChild(sel);
      card.appendChild(row);
      return card;
    };

    const makeTextCard = (key, title, desc, placeholder) => {
      const card = el("div", "pear-card");
      const row = el("div", "pear-card-row");
      const info = el("div", "pear-card-info");
      info.appendChild(el("div", "pear-card-title", title));
      info.appendChild(el("div", "pear-card-desc", desc));
      const input = el("input", "pear-input");
      input.style.width = "220px";
      input.placeholder = placeholder;
      input.value = opts[key] || "";
      input.addEventListener("change", () => {
        const trimmed = input.value.trim();
        const nextVal = key === "customWindowTitle" && !trimmed ? null : trimmed;
        opts[key] = nextVal;
        if (state.ctrl) state.ctrl.postIpc({ type: "setAppOption", key, value: nextVal });
      });
      row.appendChild(info);
      row.appendChild(input);
      card.appendChild(row);
      return card;
    };

    renderOptionGroup(body, "Window & Tray", [
      makeBoolCard("alwaysOnTop", "Always on top", "Keep the window above other applications"),
      makeBoolCard("tray", "System tray", "Minimize to system tray instead of exiting"),
      makeBoolCard(
        "appVisible",
        "Start minimized to tray",
        "Launch hidden in the system tray (enables tray icon automatically)",
        (o) => o.appVisible === false,
        (o, next) => {
          o.appVisible = !next;
          if (state.ctrl) {
            state.ctrl.postIpc({ type: "setAppOption", key: "appVisible", value: !next });
            if (next && !o.tray) {
              o.tray = true;
              state.ctrl.postIpc({ type: "setAppOption", key: "tray", value: true });
            }
          }
        }
      ),
      makeBoolCard("trayClickPlayPause", "Tray click toggles Play/Pause", "Left-clicking tray icon toggles playback"),
      makeBoolCard("hideMenu", "Hide native menu bar", "Auto-hide the top menu bar (press Alt to reveal)"),
      makeTextCard("customWindowTitle", "Custom Window Title", "Override the base application window title", "Pear Desktop"),
    ]);

    renderOptionGroup(body, "Playback & Interface", [
      makeSelectCard("language", "Language", "Interface language for menu, tray, and settings (menu updates on restart)", [
        ["", "Auto (System)"],
        ["en", "English"],
        ["ru", "Русский"],
      ]),
      makeBoolCard("resumeOnStart", "Resume last page on start", "Reopen your last YouTube Music URL on launch"),
      makeTextCard("startingPage", "Starting Page", "Optional YouTube Music path (e.g. library or explore)", "library"),
      makeBoolCard("removeUpgradeButton", "Remove Upgrade button", "Hide YouTube Music Premium promo entries"),
      makeSelectCard("likeButtons", "Like / Dislike Buttons", "Control visibility of thumb rating buttons in the player bar", [
        ["", "Default"],
        ["hide", "Hide"],
        ["force", "Force Show"],
      ]),
      makeBoolCard("swapLikeButtonsOrder", "Swap Like / Dislike order", "Reverse thumb button order in player bar"),
    ]);

    renderOptionGroup(body, "Network & System", [
      makeBoolCard("autoUpdates", "Check for updates automatically", "Check GitHub Releases for new versions on startup"),
      makeBoolCard("startAtLogin", "Start at login", "Launch Pear Desktop automatically on Windows startup"),
      makeTextCard("proxy", "HTTP / SOCKS5 Proxy", "Proxy URL applied on next startup (e.g. http://127.0.0.1:8080)", "http://127.0.0.1:8080"),
      makeBoolCard("disableHardwareAcceleration", "Disable hardware acceleration", "Disable GPU rendering in WebView2 (takes effect on restart)"),
    ]);
  }

  function renderThemesTab(body) {
    const list = el("div", "pear-section-list");
    const topCard = el("div", "pear-card");
    const row = el("div", "pear-card-row");
    const info = el("div", "pear-card-info");
    info.appendChild(el("div", "pear-card-title", t("settings.themes", "Custom CSS Themes")));
    info.appendChild(el("div", "pear-card-desc", "Load local .css files to customize YouTube Music appearance."));
    const addBtn = el("button", "pear-btn pear-btn--primary", t("settings.add_css", "+ Add CSS File"));
    addBtn.type = "button";
    addBtn.addEventListener("click", () => {
      if (state.ctrl) state.ctrl.postIpc({ type: "addThemeFile" });
    });
    row.appendChild(info);
    row.appendChild(addBtn);
    topCard.appendChild(row);
    list.appendChild(topCard);

    const themes = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.options && state.bootstrap.config.options.themes) || [];
    for (const path of themes) {
      const card = el("div", "pear-card");
      const r = el("div", "pear-card-row");
      r.appendChild(el("div", "pear-card-desc", path));
      const rm = el("button", "pear-btn", t("settings.remove", "Remove"));
      rm.type = "button";
      rm.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "removeThemeFile", path });
      });
      r.appendChild(rm);
      card.appendChild(r);
      list.appendChild(card);
    }
    body.appendChild(list);
  }

  function renderAboutTab(body) {
    const list = el("div", "pear-section-list");
    const card = el("div", "pear-card");
    const row = el("div", "pear-card-row");
    const info = el("div", "pear-card-info");
    info.appendChild(el("div", "pear-card-title", "Pear Desktop (Rust)"));
    info.appendChild(el("div", "pear-card-desc", "Native tao, wry (WebView2), Tokio, and Axum client for YouTube Music."));
    info.appendChild(el("div", "pear-card-desc", "Version: " + ((state.bootstrap && state.bootstrap.version) || "0.3.0")));
    const st = state.ctrl && state.ctrl.getState ? state.ctrl.getState() : null;
    if (st && st.currentSong) {
      info.appendChild(el("div", "pear-card-desc", "Current track: " + st.currentSong.title + " - " + st.currentSong.artist));
    }
    row.appendChild(info);
    card.appendChild(row);
    list.appendChild(card);

    const updCard = el("div", "pear-card");
    const updRow = el("div", "pear-card-row");
    const updInfo = el("div", "pear-card-info");
    const updState = getRuntimeStatus().update || {};
    updInfo.appendChild(el("div", "pear-card-title", "Updates"));
    const updDesc = el("div", "pear-card-desc");
    updDesc.id = "pear-update-status-desc";
    if (updState.checking) {
      updDesc.textContent = "Checking GitHub Releases...";
    } else if (updState.available) {
      updDesc.textContent = "New release available: v" + updState.available.version;
    } else if (updState.error) {
      updDesc.textContent = "Update check error: " + updState.error;
    } else {
      updDesc.textContent = "Check GitHub Releases for a newer version.";
    }
    updInfo.appendChild(updDesc);

    const updActions = el("div", "pear-card-actions");
    const checkBtn = el("button", "pear-btn", updState.checking ? "Checking..." : "Check for Updates");
    checkBtn.type = "button";
    checkBtn.disabled = Boolean(updState.checking);
    checkBtn.addEventListener("click", () => {
      if (state.ctrl) state.ctrl.postIpc({ type: "checkForUpdates" });
    });
    updActions.appendChild(checkBtn);

    if (updState.available && updState.available.downloadUrl) {
      const instBtn = el("button", "pear-btn pear-btn--primary", "Update & Restart");
      instBtn.type = "button";
      instBtn.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "installUpdate", download_url: updState.available.downloadUrl });
      });
      updActions.appendChild(instBtn);
    }

    updRow.appendChild(updInfo);
    updRow.appendChild(updActions);
    updCard.appendChild(updRow);
    list.appendChild(updCard);
    body.appendChild(list);
  }

  function renderBody() {
    if (!state.overlay) return;
    const body = state.overlay.querySelector(".pear-modal-body");
    if (!body) return;
    clearChildren(body);

    state.overlay.querySelectorAll(".pear-tab").forEach((tBtn) => {
      tBtn.classList.toggle("active", tBtn.getAttribute("data-tab") === state.activeTab);
    });
    updateCategoryCounts();

    const titleEl = state.overlay.querySelector(".pear-header-title");
    const countEl = state.overlay.querySelector(".pear-header-count");
    const searchWrap = state.overlay.querySelector(".pear-search-wrap");
    const clearBtn = state.overlay.querySelector(".pear-search-clear");
    const kbdHint = state.overlay.querySelector(".pear-search-kbd");

    if (searchWrap) searchWrap.classList.toggle("hidden", state.activeTab !== "plugins");
    if (clearBtn) clearBtn.style.display = state.search ? "inline-flex" : "none";
    if (kbdHint) kbdHint.style.display = state.search ? "none" : "inline-block";

    const titles = {
      plugins: t("settings.plugins", "Plugins"),
      options: t("settings.options", "General"),
      themes: t("settings.themes", "CSS Themes"),
      about: t("settings.about", "Status"),
    };
    if (titleEl) titleEl.textContent = titles[state.activeTab] || "Settings";
    if (countEl && state.activeTab !== "plugins") countEl.textContent = "";

    if (state.activeTab === "plugins") renderPluginsTab(body);
    else if (state.activeTab === "options") renderOptionsTab(body);
    else if (state.activeTab === "themes") renderThemesTab(body);
    else renderAboutTab(body);
  }

  function ensureModal() {
    if (state.overlay || !document.body) return;
    const overlay = el("div", "hidden");
    overlay.id = "pear-settings-overlay";
    overlay.addEventListener("click", (e) => {
      if (e.target === overlay) window.__PEAR_SETTINGS__.close();
    });
    overlay.addEventListener("wheel", (e) => {
      e.stopPropagation();
      const scroller = e.target && e.target.closest
        ? e.target.closest(".pear-modal-body, .pear-rail, .pear-history-list")
        : null;
      if (!scroller || scroller.scrollHeight <= scroller.clientHeight) {
        e.preventDefault();
      }
    }, { passive: false });

    const modal = el("div", "pear-modal");
    const stopHotkeys = (e) => {
      e.stopPropagation();
      if (e.type === "keydown" && e.key === "Escape") {
        window.__PEAR_SETTINGS__.close();
      } else if (
        e.type === "keydown" &&
        e.key === "/" &&
        state.activeTab === "plugins" &&
        e.target &&
        e.target.tagName !== "INPUT" &&
        e.target.tagName !== "TEXTAREA"
      ) {
        e.preventDefault();
        const sIn = overlay.querySelector(".pear-search-input");
        if (sIn) sIn.focus();
      }
    };
    modal.addEventListener("keydown", stopHotkeys);
    modal.addEventListener("keyup", stopHotkeys);
    modal.addEventListener("keypress", stopHotkeys);

    // Left Navigation Rail
    const rail = el("aside", "pear-rail");
    const brand = el("div", "pear-brand");
    brand.appendChild(createSvgIcon(ICONS.brand, "pear-brand-icon"));
    const brandText = el("div", "pear-brand-text");
    brandText.appendChild(el("span", "pear-brand-name", "Pear Desktop"));
    brandText.appendChild(el("span", "pear-brand-ver", "v" + ((state.bootstrap && state.bootstrap.version) || "0.2.0")));
    brand.appendChild(brandText);
    rail.appendChild(brand);

    const navGroup = el("div", "pear-rail-group");
    for (const [id, label, iconPaths] of [
      ["plugins", t("settings.plugins", "Plugins"), ICONS.plugins],
      ["options", t("settings.options", "General"), ICONS.options],
      ["themes", t("settings.themes", "CSS Themes"), ICONS.themes],
      ["about", t("settings.about", "Status"), ICONS.about],
    ]) {
      const tBtn = el("button", "pear-tab");
      tBtn.type = "button";
      tBtn.setAttribute("data-tab", id);
      const lead = el("span", "pear-tab-lead");
      lead.appendChild(createSvgIcon(iconPaths, "pear-nav-svg"));
      lead.appendChild(el("span", "", label));
      tBtn.appendChild(lead);
      tBtn.addEventListener("click", () => {
        state.activeTab = id;
        renderBody();
      });
      navGroup.appendChild(tBtn);
    }
    rail.appendChild(navGroup);
    rail.appendChild(el("div", "pear-rail-divider"));

    const catGroup = el("div", "pear-rail-group");
    catGroup.appendChild(el("div", "pear-rail-heading", "Categories"));
    for (const [catId, label] of [
      ["all", t("settings.all_categories", "All")],
      ["enabled", t("settings.enabled_only", "Enabled")],
      ["core-ui", "Core & UI"],
      ["audio-playback", "Audio & Playback"],
      ["integrations", "Integrations"],
      ["privacy-performance", "Privacy & Perf"],
    ]) {
      const cBtn = el("button", "pear-cat-btn");
      cBtn.type = "button";
      cBtn.setAttribute("data-cat", catId);
      cBtn.appendChild(el("span", "", label));
      cBtn.appendChild(el("span", "pear-cat-count", "0"));
      cBtn.addEventListener("click", () => {
        state.activeTab = "plugins";
        state.category = catId;
        renderBody();
      });
      catGroup.appendChild(cBtn);
    }
    rail.appendChild(catGroup);

    // Main Workspace
    const main = el("div", "pear-main");
    const header = el("div", "pear-modal-header");
    const titleWrap = el("div", "pear-modal-title");
    titleWrap.appendChild(el("span", "pear-header-title", t("settings.plugins", "Plugins")));
    titleWrap.appendChild(el("span", "pear-header-count", ""));

    const headerRight = el("div", "pear-header-right");
    const searchWrap = el("div", "pear-search-wrap");
    searchWrap.appendChild(createSvgIcon(ICONS.search, "pear-search-icon"));
    const searchInput = el("input", "pear-search-input");
    searchInput.placeholder = t("settings.search_placeholder", "Search plugins...");
    searchInput.setAttribute("aria-label", "Search plugins");
    searchInput.value = state.search;
    searchInput.addEventListener("input", () => {
      state.search = searchInput.value;
      renderBody();
    });
    const clearSearchBtn = el("button", "pear-search-clear", "×");
    clearSearchBtn.type = "button";
    clearSearchBtn.setAttribute("aria-label", "Clear search");
    clearSearchBtn.addEventListener("click", () => {
      state.search = "";
      searchInput.value = "";
      renderBody();
      searchInput.focus();
    });
    const kbdHint = el("span", "pear-search-kbd", "/");
    searchWrap.appendChild(searchInput);
    searchWrap.appendChild(clearSearchBtn);
    searchWrap.appendChild(kbdHint);

    const closeBtn = el("button", "pear-close-btn");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", "Close settings");
    closeBtn.appendChild(createSvgIcon(ICONS.close, "pear-nav-svg"));
    closeBtn.addEventListener("click", () => window.__PEAR_SETTINGS__.close());

    headerRight.appendChild(searchWrap);
    headerRight.appendChild(closeBtn);
    header.appendChild(titleWrap);
    header.appendChild(headerRight);

    const body = el("div", "pear-modal-body");
    main.appendChild(header);
    main.appendChild(body);
    modal.appendChild(rail);
    modal.appendChild(main);
    overlay.appendChild(modal);
    document.body.appendChild(overlay);
    state.overlay = overlay;
  }

  window.__PEAR_SETTINGS__ = {
    init(bootstrap, ctrl) {
      state.bootstrap = bootstrap;
      state.ctrl = ctrl;
    },
    open() {
      state.cachedAudioDevices = null;
      ensureModal();
      if (!state.overlay) return;
      renderBody();
      state.overlay.classList.remove("hidden");
    },
    close() {
      if (state.overlay) {
        state.overlay.classList.add("hidden");
        const body = state.overlay.querySelector(".pear-modal-body");
        if (body) clearChildren(body);
      }
      state.cachedAudioDevices = null;
    },
    refresh(nextBootstrap) {
      if (nextBootstrap && typeof nextBootstrap === "object") {
        state.bootstrap = nextBootstrap;
      }
      if (state.overlay && !state.overlay.classList.contains("hidden")) {
        const active = document.activeElement;
        if (
          active &&
          state.overlay.contains(active) &&
          (active.tagName === "INPUT" || active.tagName === "SELECT" || active.tagName === "TEXTAREA")
        ) {
          return;
        }
        renderBody();
      }
    },
    refreshStatus(runtimeStatus) {
      if (!state.overlay || state.overlay.classList.contains("hidden")) return;
      const banner = document.getElementById("pear-api-status-banner");
      if (banner && runtimeStatus && runtimeStatus.apiServer) {
        const apiSt = runtimeStatus.apiServer;
        banner.className = "pear-status-banner " + (apiSt.error ? "pear-status-banner--error" : "pear-status-banner--ok");
        banner.textContent = apiSt.error
          ? "Server error: " + apiSt.error
          : (apiSt.boundAddr ? "Listening on http://" + apiSt.boundAddr : "API server stopped");
      }
      if (state.activeTab === "about" && runtimeStatus && runtimeStatus.update) {
        renderBody();
      }
    },
    refreshHistory(payload) {
      const list = document.getElementById("pear-history-list");
      if (list) renderHistoryListInto(list, payload);
    },
  };
})();
