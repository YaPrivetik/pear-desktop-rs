// Pear Desktop Rust - Trusted-Types-Safe In-App Settings Modal
(function () {
  if (window.__PEAR_SETTINGS__) return;

  const state = {
    bootstrap: null,
    ctrl: null,
    activeTab: "plugins",
    search: "",
    category: "all",
    overlay: null,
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

  function t(key, fallback) {
    const map = state.bootstrap && state.bootstrap.i18n;
    return (map && map[key]) || fallback;
  }

  function createToggle(checked, onChange) {
    const btn = el("button", "pear-toggle" + (checked ? " on" : ""));
    btn.type = "button";
    btn.setAttribute("role", "switch");
    btn.setAttribute("aria-checked", String(Boolean(checked)));
    btn.addEventListener("click", () => {
      const next = !btn.classList.contains("on");
      btn.classList.toggle("on", next);
      btn.setAttribute("aria-checked", String(next));
      onChange(next);
    });
    return btn;
  }

  function renderSubConfig(plugin, pCfg, patchFn) {
    if (!pCfg.enabled) return null;
    if (plugin.id === "api-server") {
      const box = el("div", "pear-subconfig");
      const portField = el("div", "pear-field");
      portField.appendChild(el("span", "", "Port"));
      const portIn = el("input", "pear-input");
      portIn.type = "number";
      portIn.value = String(pCfg.port || 26538);
      portIn.addEventListener("change", () => patchFn({ port: Number(portIn.value) || 26538 }));
      portField.appendChild(portIn);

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

      box.appendChild(portField);
      box.appendChild(authField);
      return box;
    }

    if (plugin.id === "equalizer") {
      const box = el("div", "pear-subconfig");
      const grid = el("div", "pear-eq-grid");
      const freqs = ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
      const bands = Array.isArray(pCfg.bands) ? pCfg.bands.slice() : new Array(10).fill(0);
      while (bands.length < 10) bands.push(0);
      let eqTimer = null;
      const flushEq = () => {
        if (eqTimer) {
          clearTimeout(eqTimer);
          eqTimer = null;
        }
        patchFn({ bands: bands.slice() });
      };
      freqs.forEach((label, idx) => {
        const col = el("div", "pear-eq-band");
        const slider = el("input");
        slider.type = "range";
        slider.min = "-12";
        slider.max = "12";
        slider.step = "1";
        slider.value = String(bands[idx] || 0);
        slider.addEventListener("input", () => {
          bands[idx] = Number(slider.value);
          if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.setEqualizerBandsLive === "function") {
            window.__PEAR_PLUGINS__.setEqualizerBandsLive(bands);
          }
          clearTimeout(eqTimer);
          eqTimer = setTimeout(flushEq, 180);
        });
        slider.addEventListener("change", flushEq);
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

      const lfmRow = el("div", "pear-card-row");
      lfmRow.style.width = "100%";
      lfmRow.appendChild(el("span", "", "Last.fm Enabled"));
      lfmRow.appendChild(createToggle(Boolean(lfm.enabled), (v) => {
        patchFn({ scrobblers: { lastfm: { enabled: v } } });
      }));
      box.appendChild(lfmRow);

      const apiKeyField = el("div", "pear-field");
      apiKeyField.appendChild(el("span", "", "Last.fm API Key"));
      const apiKeyIn = el("input", "pear-input");
      apiKeyIn.placeholder = "Paste Last.fm API key";
      apiKeyIn.value = lfm.apiKey || "";
      apiKeyIn.addEventListener("change", () => {
        patchFn({ scrobblers: { lastfm: { apiKey: apiKeyIn.value.trim() } } });
      });
      apiKeyField.appendChild(apiKeyIn);
      box.appendChild(apiKeyField);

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
      box.appendChild(secretField);

      const skField = el("div", "pear-field");
      skField.appendChild(el("span", "", "Last.fm Session Key"));
      const skIn = el("input", "pear-input");
      skIn.type = "password";
      skIn.placeholder = lfm.hasSessionKey ? "Configured (type to replace)" : "Paste Last.fm session key";
      skIn.addEventListener("change", () => {
        const val = skIn.value.trim();
        if (val) patchFn({ scrobblers: { lastfm: { sessionKey: val } } });
      });
      skField.appendChild(skIn);
      box.appendChild(skField);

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
      box.appendChild(lbField);
      return box;
    }

    if (plugin.id === "downloader") {
      const box = el("div", "pear-subconfig");
      const fmtField = el("div", "pear-field");
      fmtField.appendChild(el("span", "", "Audio Format"));
      const sel = el("select", "pear-select");
      for (const fmt of ["mp3", "opus", "m4a", "flac", "wav"]) {
        const o = el("option", "", fmt);
        o.value = fmt;
        if ((pCfg.format || "mp3") === fmt) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ format: sel.value }));
      fmtField.appendChild(sel);
      box.appendChild(fmtField);

      const dirField = el("div", "pear-field");
      dirField.appendChild(el("span", "", "Download Folder"));
      const dirIn = el("input", "pear-input");
      dirIn.value = pCfg.downloadFolder || "";
      dirIn.addEventListener("change", () => patchFn({ downloadFolder: dirIn.value.trim() }));
      dirField.appendChild(dirIn);
      box.appendChild(dirField);
      return box;
    }

    if (plugin.id === "video-toggle") {
      const box = el("div", "pear-subconfig");
      const row = el("div", "pear-card-row");
      row.style.width = "100%";
      row.appendChild(el("span", "", "Hide Video Player"));
      row.appendChild(createToggle(Boolean(pCfg.hideVideo), (v) => patchFn({ hideVideo: v })));
      box.appendChild(row);
      return box;
    }

    if (plugin.id === "discord") {
      const box = el("div", "pear-subconfig");
      const row = el("div", "pear-card-row");
      row.style.width = "100%";
      row.appendChild(el("span", "", "Hide Duration Left"));
      row.appendChild(createToggle(Boolean(pCfg.hideDurationLeft), (v) => patchFn({ hideDurationLeft: v })));
      box.appendChild(row);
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
      const row = el("div", "pear-card-row");
      row.style.width = "100%";
      row.appendChild(el("span", "", "Disable Captions"));
      row.appendChild(createToggle(Boolean(pCfg.disableCaptions), (v) => patchFn({ disableCaptions: v })));
      box.appendChild(row);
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
      const populateDevices = (devs) => {
        if (!sel.isConnected) return;
        for (const d of devs) {
          if (d.kind === "audiooutput") {
            const o = el("option", "", d.label || ("Device " + d.deviceId.slice(0, 8)));
            o.value = d.deviceId;
            if (pCfg.sinkId === d.deviceId) o.selected = true;
            sel.appendChild(o);
          }
        }
      };
      if (Array.isArray(state.cachedAudioDevices)) {
        populateDevices(state.cachedAudioDevices);
      } else if (navigator.mediaDevices && typeof navigator.mediaDevices.enumerateDevices === "function") {
        navigator.mediaDevices.enumerateDevices().then((devs) => {
          state.cachedAudioDevices = devs;
          populateDevices(devs);
        }).catch(() => {});
      }
      sel.addEventListener("change", () => patchFn({ sinkId: sel.value }));
      field.appendChild(sel);
      box.appendChild(field);
      return box;
    }

    return null;
  }

  function renderPluginCards(listBox) {
    clearChildren(listBox);
    const catalog = (state.bootstrap && state.bootstrap.catalog) || [];
    const pluginsCfg = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.plugins) || {};
    const q = state.search.trim().toLowerCase();

    for (const plugin of catalog) {
      if (state.category !== "all" && plugin.category !== state.category) continue;
      if (q && !plugin.name.toLowerCase().includes(q) && !plugin.description.toLowerCase().includes(q) && !plugin.id.toLowerCase().includes(q)) {
        continue;
      }
      const pCfg = pluginsCfg[plugin.id] || {};
      const enabled = Boolean(pCfg.enabled);

      const card = el("div", "pear-card");
      const row = el("div", "pear-card-row");
      const info = el("div");
      const titleLine = el("div", "pear-card-title", plugin.name);
      titleLine.appendChild(el("span", "pear-meta-tag", plugin.runtime));
      info.appendChild(titleLine);
      info.appendChild(el("div", "pear-card-desc", plugin.description));

      const toggle = createToggle(enabled, (next) => {
        if (!state.bootstrap.config.plugins[plugin.id]) state.bootstrap.config.plugins[plugin.id] = {};
        state.bootstrap.config.plugins[plugin.id].enabled = next;
        if (state.ctrl) {
          state.ctrl.postIpc({ type: "setPluginEnabled", plugin_id: plugin.id, enabled: next });
        }
        renderPluginCards(listBox);
      });

      row.appendChild(info);
      row.appendChild(toggle);
      card.appendChild(row);

      const sub = renderSubConfig(plugin, pCfg, (patch) => {
        Object.assign(state.bootstrap.config.plugins[plugin.id], patch);
        if (state.ctrl) {
          state.ctrl.postIpc({ type: "updatePluginConfig", plugin_id: plugin.id, patch });
        }
      });
      if (sub) card.appendChild(sub);

      listBox.appendChild(card);
    }
  }

  function renderPluginsTab(body) {
    const searchRow = el("div", "pear-search-row");
    const searchInput = el("input", "pear-input");
    searchInput.placeholder = t("settings.search_placeholder", "Search 38 plugins...");
    searchInput.value = state.search;

    const catSelect = el("select", "pear-select");
    for (const [val, label] of [
      ["all", t("settings.all_categories", "All Categories")],
      ["core-ui", "Core & UI"],
      ["audio-playback", "Audio & Playback"],
      ["integrations", "Integrations"],
      ["privacy-performance", "Privacy & Performance"],
    ]) {
      const o = el("option", "", label);
      o.value = val;
      if (state.category === val) o.selected = true;
      catSelect.appendChild(o);
    }

    searchRow.appendChild(searchInput);
    searchRow.appendChild(catSelect);
    body.appendChild(searchRow);

    const listBox = el("div", "pear-plugin-list");
    body.appendChild(listBox);

    searchInput.addEventListener("input", () => {
      state.search = searchInput.value;
      renderPluginCards(listBox);
    });
    catSelect.addEventListener("change", () => {
      state.category = catSelect.value;
      renderPluginCards(listBox);
    });

    renderPluginCards(listBox);
  }

  function renderOptionsTab(body) {
    const opts = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.options) || {};
    const boolItems = [
      ["alwaysOnTop", "Always on top", "Keep the window above other applications"],
      ["tray", "System tray", "Minimize to system tray instead of exiting"],
      ["trayClickPlayPause", "Tray click toggles Play/Pause", "Left-clicking tray icon toggles playback"],
      ["startAtLogin", "Start at login", "Launch Pear Desktop automatically on Windows startup"],
      ["resumeOnStart", "Resume last page on start", "Reopen your last YouTube Music URL on launch"],
      ["removeUpgradeButton", "Remove Upgrade button", "Hide YouTube Music Premium promo entries"],
      ["swapLikeButtonsOrder", "Swap Like / Dislike order", "Reverse thumb button order in player bar"],
      ["hideMenu", "Hide native menu bar", "Auto-hide the top menu bar (press Alt to reveal)"],
      ["disableHardwareAcceleration", "Disable hardware acceleration", "Disable GPU rendering in WebView2 (takes effect on restart)"],
    ];

    for (const [key, title, desc] of boolItems) {
      const card = el("div", "pear-card");
      const row = el("div", "pear-card-row");
      const info = el("div");
      info.appendChild(el("div", "pear-card-title", title));
      info.appendChild(el("div", "pear-card-desc", desc));
      row.appendChild(info);
      row.appendChild(
        createToggle(Boolean(opts[key]), (next) => {
          opts[key] = next;
          if (state.ctrl) state.ctrl.postIpc({ type: "setAppOption", key, value: next });
        })
      );
      card.appendChild(row);
      body.appendChild(card);
    }

    const selectItems = [
      ["language", "Language", "Interface language for menu, tray, and settings (menu updates on restart)", [
        ["", "Auto (System)"],
        ["en", "English"],
        ["ru", "Русский"],
      ]],
      ["likeButtons", "Like / Dislike Buttons", "Control visibility of thumb rating buttons in the player bar", [
        ["", "Default"],
        ["hide", "Hide"],
        ["force", "Force Show"],
      ]],
    ];
    for (const [key, title, desc, choices] of selectItems) {
      const card = el("div", "pear-card");
      card.appendChild(el("div", "pear-card-title", title));
      card.appendChild(el("div", "pear-card-desc", desc));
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
      card.appendChild(sel);
      body.appendChild(card);
    }

    const textItems = [
      ["startingPage", "Starting Page", "Optional YouTube Music path (e.g. library or explore)", "library"],
      ["customWindowTitle", "Custom Window Title", "Override the base application window title", "Pear Desktop"],
      ["proxy", "HTTP / SOCKS5 Proxy", "Proxy URL applied on next startup (e.g. http://127.0.0.1:8080)", "http://127.0.0.1:8080"],
    ];
    for (const [key, title, desc, placeholder] of textItems) {
      const card = el("div", "pear-card");
      card.appendChild(el("div", "pear-card-title", title));
      card.appendChild(el("div", "pear-card-desc", desc));
      const input = el("input", "pear-input");
      input.placeholder = placeholder;
      input.value = opts[key] || "";
      input.addEventListener("change", () => {
        const trimmed = input.value.trim();
        const nextVal = key === "customWindowTitle" && !trimmed ? null : trimmed;
        opts[key] = nextVal;
        if (state.ctrl) state.ctrl.postIpc({ type: "setAppOption", key, value: nextVal });
      });
      card.appendChild(input);
      body.appendChild(card);
    }
  }

  function renderThemesTab(body) {
    const topCard = el("div", "pear-card");
    const row = el("div", "pear-card-row");
    const info = el("div");
    info.appendChild(el("div", "pear-card-title", t("settings.themes", "Custom CSS Themes")));
    info.appendChild(el("div", "pear-card-desc", "Load local .css files to customize YouTube Music appearance."));
    const addBtn = el("button", "pear-btn", t("settings.add_css", "+ Add CSS File"));
    addBtn.addEventListener("click", () => {
      if (state.ctrl) state.ctrl.postIpc({ type: "addThemeFile" });
    });
    row.appendChild(info);
    row.appendChild(addBtn);
    topCard.appendChild(row);
    body.appendChild(topCard);

    const themes = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.options && state.bootstrap.config.options.themes) || [];
    for (const path of themes) {
      const card = el("div", "pear-card");
      const r = el("div", "pear-card-row");
      r.appendChild(el("div", "pear-card-desc", path));
      const rm = el("button", "pear-btn", t("settings.remove", "Remove"));
      rm.addEventListener("click", () => {
        if (state.ctrl) state.ctrl.postIpc({ type: "removeThemeFile", path });
      });
      r.appendChild(rm);
      card.appendChild(r);
      body.appendChild(card);
    }
  }

  function renderAboutTab(body) {
    const card = el("div", "pear-card");
    card.appendChild(el("div", "pear-card-title", "Pear Desktop (Rust Rewrite)"));
    card.appendChild(el("div", "pear-card-desc", "Native tao + wry (WebView2) + Tokio + Axum rewrite of pear-devs/pear-desktop."));
    card.appendChild(el("div", "pear-card-desc", "Version: " + ((state.bootstrap && state.bootstrap.version) || "0.1.0")));
    const st = state.ctrl && state.ctrl.getState ? state.ctrl.getState() : null;
    if (st && st.currentSong) {
      card.appendChild(el("div", "pear-card-desc", "Current track: " + st.currentSong.title + " — " + st.currentSong.artist));
    }
    body.appendChild(card);
  }

  function renderBody() {
    if (!state.overlay) return;
    const body = state.overlay.querySelector(".pear-modal-body");
    if (!body) return;
    clearChildren(body);

    state.overlay.querySelectorAll(".pear-tab").forEach((t) => {
      t.classList.toggle("active", t.getAttribute("data-tab") === state.activeTab);
    });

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

    const modal = el("div", "pear-modal");
    const stopHotkeys = (e) => {
      e.stopPropagation();
      if (e.type === "keydown" && e.key === "Escape") {
        window.__PEAR_SETTINGS__.close();
      }
    };
    modal.addEventListener("keydown", stopHotkeys);
    modal.addEventListener("keyup", stopHotkeys);
    modal.addEventListener("keypress", stopHotkeys);

    const header = el("div", "pear-modal-header");
    const titleWrap = el("div", "pear-modal-title");
    titleWrap.appendChild(el("span", "", "🍐 " + t("settings.title", "Pear Desktop")));
    titleWrap.appendChild(el("span", "pear-badge", "RUST"));
    const closeBtn = el("button", "pear-close-btn", "×");
    closeBtn.addEventListener("click", () => window.__PEAR_SETTINGS__.close());
    header.appendChild(titleWrap);
    header.appendChild(closeBtn);

    const tabs = el("div", "pear-tabs");
    for (const [id, label] of [
      ["plugins", t("settings.plugins", "Plugins")],
      ["options", t("settings.options", "Options")],
      ["themes", t("settings.themes", "CSS Themes")],
      ["about", t("settings.about", "About")],
    ]) {
      const tBtn = el("button", "pear-tab", label);
      tBtn.setAttribute("data-tab", id);
      tBtn.addEventListener("click", () => {
        state.activeTab = id;
        renderBody();
      });
      tabs.appendChild(tBtn);
    }

    const body = el("div", "pear-modal-body");
    modal.appendChild(header);
    modal.appendChild(tabs);
    modal.appendChild(body);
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
  };
})();
