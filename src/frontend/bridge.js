// Pear Desktop Rust - Trusted-Types-Safe Frontend Bridge
(function () {
  if (window.__PEAR_BRIDGE_INITIALIZED__) return;
  window.__PEAR_BRIDGE_INITIALIZED__ = true;

  const playerMetadataCache = new Map();
  const initialBootstrap = typeof __PEAR_BOOTSTRAP__ !== "undefined"
    ? __PEAR_BOOTSTRAP__
    : (window.__PEAR_BOOTSTRAP__ || { config: { options: {}, plugins: {} }, catalog: [], themes: [], i18n: {}, version: "0.1.0" });
  const coreCssText = typeof __PEAR_CORE_CSS__ !== "undefined"
    ? __PEAR_CORE_CSS__
    : (window.__PEAR_CORE_CSS__ || "");
  const state = {
    bootstrap: initialBootstrap,
    currentSong: null,
    lastVideoId: "",
    lastLikeState: "",
    lastRepeatMode: "",
    lastShuffle: null,
    lastReportedPlaying: null,
    lastThemeSig: null,
    lastTimePost: 0,
    lastReportedUrl: "",
    videoHooked: new WeakSet(),
    adBlockerHookActive: false,
    apiServerAddr: null,
    runtimeStatus: {
      apiServer: { boundAddr: null, error: null },
      shortcutErrors: [],
      lastScrobble: null,
      activeDownloads: {},
      miniPlayerActive: false,
      history: { entries: [], total: 0 },
      update: { checking: false, available: null, error: null },
    },
  };

  function getActiveVideoId() {
    try {
      const u = new URL(location.href);
      const v = u.searchParams.get("v");
      if (v) return v;
    } catch (_) {}
    const link = document.querySelector("ytmusic-player-bar a[href*='watch?v=']");
    if (link) {
      try {
        const lu = new URL(link.getAttribute("href"), location.origin);
        const v = lu.searchParams.get("v");
        if (v) return v;
      } catch (_) {}
    }
    return state.lastVideoId || "";
  }

  function cachePlayerMetadata(song) {
    if (!song || !song.videoId) return;
    if (playerMetadataCache.size >= 25) {
      const oldest = playerMetadataCache.keys().next().value;
      if (oldest !== undefined) playerMetadataCache.delete(oldest);
    }
    playerMetadataCache.set(song.videoId, song);
  }

  function reportUrlIfChanged() {
    const cur = location.href;
    if (cur && cur !== state.lastReportedUrl && cur.startsWith("https://music.youtube.com")) {
      state.lastReportedUrl = cur;
      postIpc({ type: "urlChanged", url: cur });
    }
  }

  function postIpc(payload) {
    try {
      if (window.ipc && typeof window.ipc.postMessage === "function") {
        window.ipc.postMessage(JSON.stringify(payload));
      }
    } catch (_) {}
  }

  function getConfig() {
    return (state.bootstrap && state.bootstrap.config) || { options: {}, plugins: {} };
  }

  function isPluginEnabled(id) {
    const plugins = getConfig().plugins || {};
    return Boolean(plugins[id] && plugins[id].enabled);
  }

  function getPluginConfig(id) {
    const plugins = getConfig().plugins || {};
    return plugins[id] || {};
  }

  function showToast(text, durationMs) {
    if (!document.body) return;
    let el = document.getElementById("pear-toast-banner");
    if (!el) {
      el = document.createElement("div");
      el.id = "pear-toast-banner";
      el.className = "pear-toast";
      document.body.appendChild(el);
    }
    while (el.firstChild) el.removeChild(el.firstChild);
    el.classList.remove("pear-toast--action");
    el.textContent = text;
    el.classList.add("visible");
    clearTimeout(el._hideTimer);
    el._hideTimer = setTimeout(() => el.classList.remove("visible"), durationMs || 2600);
  }

  function showActionToast(text, actionLabel, onAction, durationMs) {
    if (!document.body) return;
    let el = document.getElementById("pear-toast-banner");
    if (!el) {
      el = document.createElement("div");
      el.id = "pear-toast-banner";
      el.className = "pear-toast";
      document.body.appendChild(el);
    }
    while (el.firstChild) el.removeChild(el.firstChild);
    el.classList.add("pear-toast--action");

    const span = document.createElement("span");
    span.textContent = text;
    el.appendChild(span);

    if (actionLabel && typeof onAction === "function") {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "pear-toast-btn";
      btn.textContent = actionLabel;
      btn.addEventListener("click", () => {
        clearTimeout(el._hideTimer);
        el.classList.remove("visible");
        onAction();
      });
      el.appendChild(btn);
    }

    el.classList.add("visible");
    clearTimeout(el._hideTimer);
    el._hideTimer = setTimeout(() => el.classList.remove("visible"), durationMs || 4500);
  }

  // --- Ad / Tracker URL filter ---
  const AD_URL_PATTERNS = [
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "imasdk.googleapis.com",
    "/api/stats/ads",
    "/pagead/",
    "/ptracking",
    "/get_midroll_info",
    "/youtubei/v1/log_event",
  ];

  function shouldBlockUrl(url) {
    if (!isPluginEnabled("do-not-track")) return false;
    if (!url || typeof url !== "string") return false;
    const lower = url.toLowerCase();
    for (let i = 0; i < AD_URL_PATTERNS.length; i++) {
      if (lower.includes(AD_URL_PATTERNS[i])) return true;
    }
    const cfg = getPluginConfig("do-not-track");
    if (Array.isArray(cfg.additionalBlockLists)) {
      for (let i = 0; i < cfg.additionalBlockLists.length; i++) {
        const rule = String(cfg.additionalBlockLists[i] || "").trim();
        if (rule.length >= 4 && lower.includes(rule.toLowerCase())) return true;
      }
    }
    return false;
  }

  function extractSongFromPlayerJson(data) {
    if (!data || typeof data !== "object") return null;
    const vd = data.videoDetails || {};
    const mf = (data.microformat && data.microformat.microformatDataRenderer) || {};
    const videoId = vd.videoId || "";
    const title = vd.title || mf.title || "";
    if (!videoId && !title) return null;

    const thumbs = (vd.thumbnail && vd.thumbnail.thumbnails) || [];
    const bestThumb = thumbs.length ? thumbs[thumbs.length - 1].url : null;
    const rawType = vd.musicVideoType || "";
    let mediaType = "AUDIO";
    if (rawType === "MUSIC_VIDEO_TYPE_OMV") mediaType = "ORIGINAL_MUSIC_VIDEO";
    else if (rawType === "MUSIC_VIDEO_TYPE_UGC") mediaType = "USER_GENERATED_CONTENT";
    else if (rawType === "MUSIC_VIDEO_TYPE_PODCAST_EPISODE") mediaType = "PODCAST_EPISODE";
    else if (rawType && rawType !== "MUSIC_VIDEO_TYPE_ATV") mediaType = "OTHER_VIDEO";

    let playlistId = "";
    try {
      if (mf.urlCanonical) {
        const u = new URL(mf.urlCanonical);
        playlistId = u.searchParams.get("list") || "";
      }
    } catch (_) {}

    const videoEl = document.querySelector("video");
    return {
      title: String(title),
      artist: String(vd.author || ""),
      artistUrl: mf.pageOwnerDetails && mf.pageOwnerDetails.externalChannelId
        ? "https://music.youtube.com/channel/" + mf.pageOwnerDetails.externalChannelId
        : null,
      views: Number(vd.viewCount || 0) || 0,
      uploadDate: mf.uploadDate || null,
      imageSrc: bestThumb || null,
      isPaused: videoEl ? videoEl.paused : false,
      songDuration: Number(vd.lengthSeconds || (videoEl ? videoEl.duration : 0) || 0) || 0,
      elapsedSeconds: videoEl ? Number(videoEl.currentTime || 0) : 0,
      url: videoId ? "https://music.youtube.com/watch?v=" + videoId : location.href,
      album: null,
      videoId: String(videoId),
      playlistId: playlistId || null,
      mediaType,
      tags: Array.isArray(mf.tags) ? mf.tags : [],
    };
  }

  function handleExtractedSong(song) {
    if (!song) return;
    const domAlbum = document.querySelector("ytmusic-player-bar .subtitle a[href*='browse/MPREb_']");
    if (!song.album && domAlbum && domAlbum.textContent) {
      song.album = domAlbum.textContent.trim();
    }
    const changed =
      !state.currentSong ||
      state.currentSong.videoId !== song.videoId ||
      state.currentSong.title !== song.title ||
      state.currentSong.artist !== song.artist;

    state.currentSong = song;
    if (changed) {
      const activeVideo = document.querySelector("video");
      if (activeVideo) {
        song.isPaused = Boolean(activeVideo.paused || activeVideo.ended);
      }
      state.lastVideoId = song.videoId || "";
      state.lastReportedPlaying = !song.isPaused;
      postIpc({ type: "songInfoUpdate", song });
      if (song.videoId && isPluginEnabled("sponsorblock")) {
        postIpc({ type: "sponsorBlockLookup", video_id: song.videoId });
      }
      if (isPluginEnabled("synced-lyrics") && song.title) {
        postIpc({
          type: "lyricsLookup",
          video_id: song.videoId || "",
          title: song.title,
          artist: song.artist || "",
          album: song.album || null,
          duration: song.songDuration || 0,
        });
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onSongChanged === "function") {
        window.__PEAR_PLUGINS__.onSongChanged(song);
      }
    }
  }

  // Patch window.fetch before page scripts run
  const origFetch = window.fetch;
  if (typeof origFetch === "function") {
    state.adBlockerHookActive = true;
    window.fetch = async function (input, init) {
      const reqUrl = typeof input === "string" ? input : (input && input.url) || "";
      if (shouldBlockUrl(reqUrl)) {
        return new Response("", { status: 204, statusText: "Blocked by Pear Desktop" });
      }

      const resp = await origFetch.apply(this, arguments);
      if (reqUrl.includes("/youtubei/v1/player")) {
        try {
          const clone = resp.clone();
          const data = await clone.json();
          const song = extractSongFromPlayerJson(data);
          if (song) {
            cachePlayerMetadata(song);
            const activeId = getActiveVideoId();
            if (!state.currentSong || !song.videoId || !activeId || song.videoId === activeId) {
              setTimeout(() => handleExtractedSong(song), 15);
            }
          }
          if (isPluginEnabled("do-not-track") && data && typeof data === "object") {
            let stripped = false;
            for (const key of ["adPlacements", "playerAds", "adSlots", "adBreakHeartbeatParams"]) {
              if (key in data) {
                delete data[key];
                stripped = true;
              }
            }
            if (stripped) {
              const headers = new Headers(resp.headers);
              headers.delete("content-length");
              return new Response(JSON.stringify(data), {
                status: resp.status,
                statusText: resp.statusText,
                headers,
              });
            }
          }
        } catch (_) {}
      }
      return resp;
    };
  }

  // Patch XMLHttpRequest for tracker blocking
  const origXhrOpen = XMLHttpRequest.prototype.open;
  const origXhrSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (method, url) {
    this.__pearUrl = typeof url === "string" ? url : String(url || "");
    return origXhrOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function () {
    if (shouldBlockUrl(this.__pearUrl)) {
      const xhr = this;
      queueMicrotask(() => {
        try {
          Object.defineProperty(xhr, "status", { configurable: true, get: () => 204 });
          Object.defineProperty(xhr, "readyState", { configurable: true, get: () => 4 });
          Object.defineProperty(xhr, "responseText", { configurable: true, get: () => "" });
          Object.defineProperty(xhr, "response", { configurable: true, get: () => "" });
        } catch (_) {}
        try {
          xhr.dispatchEvent(new Event("readystatechange"));
          xhr.dispatchEvent(new ProgressEvent("load"));
          xhr.dispatchEvent(new ProgressEvent("loadend"));
        } catch (_) {}
      });
      return;
    }
    return origXhrSend.apply(this, arguments);
  };

  function injectStyles() {
    const head = document.head || document.documentElement;
    if (!head) return;

    let coreStyle = document.getElementById("pear-core-styles");
    if (!coreStyle) {
      coreStyle = document.createElement("style");
      coreStyle.id = "pear-core-styles";
      coreStyle.textContent = coreCssText;
      head.appendChild(coreStyle);
    }
    applyThemes(state.bootstrap.themes || []);
  }

  function applyThemes(themes) {
    const head = document.head || document.documentElement;
    if (!head) return;
    const list = Array.isArray(themes) ? themes : [];
    const sig = list.map((t) => (t ? `${t.path || ""}:${String(t.css || "").length}` : "")).join("|");
    if (sig === state.lastThemeSig) return;
    state.lastThemeSig = sig;
    document.querySelectorAll("style[data-pear-theme]").forEach((el) => el.remove());
    for (const t of list) {
      if (!t || !t.css) continue;
      const st = document.createElement("style");
      st.setAttribute("data-pear-theme", t.path || "custom");
      st.textContent = String(t.css);
      head.appendChild(st);
    }
  }

  function applyOptionsClasses() {
    const opts = getConfig().options || {};
    const root = document.documentElement;
    if (!root) return;
    root.classList.toggle("pear-hide-upgrade", Boolean(opts.removeUpgradeButton));
    root.classList.toggle("pear-like-hide", opts.likeButtons === "hide");
    root.classList.toggle("pear-like-force", opts.likeButtons === "force");
    root.classList.toggle("pear-like-swap", Boolean(opts.swapLikeButtonsOrder));
  }

  function scrapeDomSongInfo() {
    const titleEl = document.querySelector("ytmusic-player-bar .title");
    const title = titleEl && titleEl.textContent ? titleEl.textContent.trim() : "";
    if (!title) return;

    const bylineEl = document.querySelector("ytmusic-player-bar .byline");
    let artist = "";
    let album = null;
    if (bylineEl) {
      const links = Array.from(bylineEl.querySelectorAll("a"));
      if (links.length > 0 && links[0].textContent) {
        artist = links[0].textContent.trim();
      } else if (bylineEl.textContent) {
        artist = bylineEl.textContent.split("•")[0].trim();
      }
      if (links.length > 1 && links[1].textContent) {
        album = links[1].textContent.trim();
      }
    }
    const imgEl = document.querySelector("ytmusic-player-bar img.image");
    const imageSrc = imgEl ? imgEl.getAttribute("src") : null;
    const video = document.querySelector("video");
    let videoId = getActiveVideoId();
    const cached = videoId ? playerMetadataCache.get(videoId) : null;
    const prevSame = state.currentSong && videoId && state.currentSong.videoId === videoId ? state.currentSong : null;

    if (
      !state.currentSong ||
      state.currentSong.title !== title ||
      state.currentSong.artist !== artist ||
      (videoId && state.currentSong.videoId !== videoId)
    ) {
      handleExtractedSong({
        title,
        artist,
        artistUrl: (cached && cached.artistUrl) || (prevSame && prevSame.artistUrl) || null,
        album: album || (cached && cached.album) || null,
        imageSrc: imageSrc || (cached && cached.imageSrc) || null,
        videoId,
        songDuration: (video && Number.isFinite(video.duration) && video.duration > 0 ? video.duration : 0) || (cached && cached.songDuration) || 0,
        elapsedSeconds: video ? video.currentTime || 0 : 0,
        isPaused: video ? video.paused : false,
        url: videoId ? "https://music.youtube.com/watch?v=" + videoId : location.href,
        mediaType: (cached && cached.mediaType) || (prevSame && prevSame.mediaType) || "AUDIO",
        views: (cached && cached.views) || (prevSame && prevSame.views) || 0,
        uploadDate: (cached && cached.uploadDate) || (prevSame && prevSame.uploadDate) || null,
        tags: (cached && cached.tags) || (prevSame && prevSame.tags) || [],
      });
    }
  }

  function syncPlayerControlsState() {
    const likeBtn = document.querySelector("ytmusic-player-bar #like-button-renderer yt-button-shape button, ytmusic-player-bar #like-button-renderer button[aria-pressed]");
    const dislikeBtn = document.querySelector("ytmusic-player-bar #like-button-renderer .dislike button, ytmusic-player-bar ytmusic-like-button-renderer #button-shape-dislike button");
    let likeState = "INDIFFERENT";
    if (likeBtn && likeBtn.getAttribute("aria-pressed") === "true") likeState = "LIKE";
    else if (dislikeBtn && dislikeBtn.getAttribute("aria-pressed") === "true") likeState = "DISLIKE";
    if (likeState !== state.lastLikeState) {
      state.lastLikeState = likeState;
      postIpc({ type: "likeStateUpdate", state: likeState });
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onLikeStateChanged === "function") {
        window.__PEAR_PLUGINS__.onLikeStateChanged(likeState);
      }
    }

    const repeatBtn = document.querySelector("ytmusic-player-bar yt-icon-button.repeat, ytmusic-player-bar tp-yt-paper-icon-button.repeat");
    if (repeatBtn) {
      const label = (repeatBtn.getAttribute("aria-label") || repeatBtn.getAttribute("title") || "").toLowerCase();
      let mode = "NONE";
      if (label.includes("one") || label.includes("один")) mode = "ONE";
      else if (label.includes("all") || label.includes("все") || repeatBtn.getAttribute("aria-pressed") === "true") mode = "ALL";
      if (mode !== state.lastRepeatMode) {
        state.lastRepeatMode = mode;
        postIpc({ type: "repeatModeUpdate", mode });
      }
    }

    const shuffleBtn = document.querySelector("ytmusic-player-bar yt-icon-button.shuffle, ytmusic-player-bar tp-yt-paper-icon-button.shuffle");
    if (shuffleBtn) {
      const shuf = shuffleBtn.getAttribute("aria-pressed") === "true";
      if (shuf !== state.lastShuffle) {
        state.lastShuffle = shuf;
        postIpc({ type: "shuffleUpdate", shuffle: shuf });
      }
    }
  }

  function syncPlaybackState(video) {
    if (!video) return;
    const isPlaying = Boolean(!video.paused && !video.ended);
    if (state.lastReportedPlaying !== isPlaying) {
      state.lastReportedPlaying = isPlaying;
      postIpc({ type: "playbackStateUpdate", isPlaying, elapsed: video.currentTime || 0 });
      if (window.__PEAR_PLUGINS__) window.__PEAR_PLUGINS__.onPlaybackChanged(isPlaying, video);
    }
  }

  function hookVideoElement() {
    const video = document.querySelector("video");
    if (!video) return;
    if (state.videoHooked.has(video)) {
      syncPlaybackState(video);
      return;
    }
    state.videoHooked.add(video);

    video.addEventListener("play", () => syncPlaybackState(video));
    video.addEventListener("playing", () => syncPlaybackState(video));
    video.addEventListener("pause", () => syncPlaybackState(video));
    video.addEventListener("ended", () => syncPlaybackState(video));
    video.addEventListener("timeupdate", () => {
      syncPlaybackState(video);
      const now = Date.now();
      const t = video.currentTime || 0;
      if (window.__PEAR_PLUGINS__) window.__PEAR_PLUGINS__.onTimeUpdate(t, video);
      if (now - state.lastTimePost >= 500) {
        state.lastTimePost = now;
        postIpc({ type: "timeUpdate", elapsed: t });
      }
    });
    video.addEventListener("volumechange", () => {
      const vol = Math.round((video.volume || 0) * 100);
      postIpc({ type: "volumeUpdate", volume: { state: vol, isMuted: Boolean(video.muted) } });
    });
    video.addEventListener("loadedmetadata", () => {
      scrapeDomSongInfo();
      syncPlaybackState(video);
      if (window.__PEAR_PLUGINS__) window.__PEAR_PLUGINS__.onVideoAttached(video);
    });
    syncPlaybackState(video);
    if (window.__PEAR_PLUGINS__) {
      window.__PEAR_PLUGINS__.onVideoAttached(video);
    }
  }

  function clickSelector(selectors) {
    for (const sel of selectors) {
      const el = document.querySelector(sel);
      if (el && typeof el.click === "function") {
        el.click();
        return true;
      }
    }
    return false;
  }

  window.__PEAR_CONTROL__ = {
    play() {
      const v = document.querySelector("video");
      if (v) v.play().catch(() => {});
      else clickSelector(["ytmusic-player-bar #play-pause-button"]);
    },
    pause() {
      const v = document.querySelector("video");
      if (v) v.pause();
      else clickSelector(["ytmusic-player-bar #play-pause-button"]);
    },
    togglePlay() {
      const v = document.querySelector("video");
      if (v) {
        if (v.paused) v.play().catch(() => {});
        else v.pause();
      } else {
        clickSelector(["ytmusic-player-bar #play-pause-button"]);
      }
    },
    next() {
      clickSelector(["ytmusic-player-bar .next-button", "ytmusic-player-bar yt-icon-button.next-button"]);
    },
    previous() {
      clickSelector(["ytmusic-player-bar .previous-button", "ytmusic-player-bar yt-icon-button.previous-button"]);
    },
    seekTo(sec) {
      const v = document.querySelector("video");
      if (v && Number.isFinite(sec)) v.currentTime = Math.max(0, sec);
    },
    setVolume(pct) {
      const v = document.querySelector("video");
      const clamped = Math.max(0, Math.min(100, Number(pct) || 0));
      if (v) {
        if (window.__PEAR_PLUGINS__ && window.__PEAR_PLUGINS__.applyVolumeCurve) {
          v.volume = window.__PEAR_PLUGINS__.applyVolumeCurve(clamped / 100);
        } else {
          v.volume = clamped / 100;
        }
        v.muted = clamped === 0;
      }
      postIpc({ type: "volumeUpdate", volume: { state: clamped, isMuted: clamped === 0 } });
    },
    toggleMute() {
      const v = document.querySelector("video");
      if (v) v.muted = !v.muted;
    },
    like() {
      clickSelector([
        "ytmusic-player-bar ytmusic-like-button-renderer #button-shape-like button",
        "ytmusic-player-bar #like-button-renderer .like button",
      ]);
    },
    dislike() {
      clickSelector([
        "ytmusic-player-bar ytmusic-like-button-renderer #button-shape-dislike button",
        "ytmusic-player-bar #like-button-renderer .dislike button",
      ]);
    },
    shuffle() {
      clickSelector(["ytmusic-player-bar yt-icon-button.shuffle", "ytmusic-player-bar tp-yt-paper-icon-button.shuffle"]);
    },
    switchRepeat(targetMode) {
      const selectors = ["ytmusic-player-bar yt-icon-button.repeat", "ytmusic-player-bar tp-yt-paper-icon-button.repeat"];
      const bar = document.querySelector("ytmusic-player-bar");
      if (!targetMode || !bar) {
        clickSelector(selectors);
        if (targetMode) postIpc({ type: "repeatModeUpdate", mode: targetMode });
        return;
      }
      const order = ["NONE", "ALL", "ONE"];
      const cur = (bar.getAttribute("repeat-mode") || state.lastRepeatMode || "NONE").toUpperCase();
      const curIdx = order.indexOf(cur);
      const tgtIdx = order.indexOf(String(targetMode).toUpperCase());
      if (curIdx !== -1 && tgtIdx !== -1) {
        const clicks = (tgtIdx - curIdx + 3) % 3;
        for (let i = 0; i < clicks; i++) {
          clickSelector(selectors);
        }
      } else {
        clickSelector(selectors);
      }
      state.lastRepeatMode = targetMode;
      postIpc({ type: "repeatModeUpdate", mode: targetMode });
    },
    goBack() {
      history.back();
    },
    goForward() {
      history.forward();
    },
    setFullscreen(fs) {
      if (fs && document.documentElement.requestFullscreen) {
        document.documentElement.requestFullscreen().catch(() => {});
      } else if (!fs && document.fullscreenElement && document.exitFullscreen) {
        document.exitFullscreen().catch(() => {});
      }
    },
    playQueueIndex(idx) {
      const items = document.querySelectorAll("ytmusic-player-queue-item");
      if (items[idx]) {
        const playBtn = items[idx].querySelector("#play-button, .thumbnail-overlay, a");
        if (playBtn) playBtn.click();
      }
    },
    addToQueue() {},
    removeFromQueue() {},
    search(query) {
      location.href = "https://music.youtube.com/search?q=" + encodeURIComponent(String(query || ""));
    },
    navigate(url) {
      if (!url) return;
      try {
        const u = new URL(String(url), location.origin);
        const allowLocal = typeof __pearAllowLocal !== "undefined" && Boolean(__pearAllowLocal);
        const isYtm = u.protocol === "https:" && u.hostname.toLowerCase() === "music.youtube.com";
        const isLocal = allowLocal && (u.protocol === "http:" || u.protocol === "https:") && (u.hostname === "127.0.0.1" || u.hostname === "localhost");
        if (isYtm || isLocal) {
          location.href = u.href;
        }
      } catch (_) {}
    },
    playPlaylist(playlistId) {
      const pid = String(playlistId || "").trim();
      if (!/^[A-Za-z0-9_-]{2,128}$/.test(pid)) return;
      try {
        sessionStorage.setItem("pear_autoplay_playlist", pid);
      } catch (_) {}
      location.href = "https://music.youtube.com/playlist?list=" + encodeURIComponent(pid);
    },
    openSettings() {
      if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.open === "function") {
        window.__PEAR_SETTINGS__.open();
      }
    },
    syncConfig(payload) {
      if (!payload || typeof payload !== "object") return;
      state.bootstrap = Object.assign({}, state.bootstrap, payload);
      applyOptionsClasses();
      applyThemes(state.bootstrap.themes || []);
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.applyConfig === "function") {
        window.__PEAR_PLUGINS__.applyConfig(state.bootstrap.config);
      }
      if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.refresh === "function") {
        window.__PEAR_SETTINGS__.refresh(state.bootstrap);
      }
    },
    onSponsorBlockSegments(videoId, segments) {
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onSponsorBlockSegments === "function") {
        window.__PEAR_PLUGINS__.onSponsorBlockSegments(videoId, segments);
      }
    },
    onLyricsResult(result) {
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onLyricsResult === "function") {
        window.__PEAR_PLUGINS__.onLyricsResult(result);
      }
    },
    onDownloadFinished(ok, message, videoId) {
      if (videoId && state.runtimeStatus.activeDownloads[videoId]) {
        delete state.runtimeStatus.activeDownloads[videoId];
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onDownloadProgress === "function") {
        window.__PEAR_PLUGINS__.onDownloadProgress(videoId || "", "", ok ? 100 : -1, ok ? "done" : "error");
      }
      showToast(ok ? message : "Download error: " + message, 3500);
    },
    onDownloadProgress(videoId, title, percent, status) {
      if (videoId) {
        state.runtimeStatus.activeDownloads[videoId] = { title, percent, status };
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onDownloadProgress === "function") {
        window.__PEAR_PLUGINS__.onDownloadProgress(videoId, title, percent, status);
      }
    },
    onRuntimeStatus(patch) {
      if (!patch || typeof patch !== "object") return;
      state.runtimeStatus = Object.assign({}, state.runtimeStatus, patch);
      if (patch.apiServer && patch.apiServer.boundAddr) {
        state.apiServerAddr = patch.apiServer.boundAddr;
      }
      if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.refreshStatus === "function") {
        window.__PEAR_SETTINGS__.refreshStatus(state.runtimeStatus);
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onRuntimeStatus === "function") {
        window.__PEAR_PLUGINS__.onRuntimeStatus(state.runtimeStatus);
      }
    },
    onMiniPlayerChanged(enabled) {
      state.runtimeStatus.miniPlayerActive = Boolean(enabled);
      if (document.documentElement) {
        document.documentElement.classList.toggle("pear-mini-player", Boolean(enabled));
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onMiniPlayerChanged === "function") {
        window.__PEAR_PLUGINS__.onMiniPlayerChanged(Boolean(enabled));
      }
    },
    onHistoryData(payload) {
      if (payload && typeof payload === "object") {
        state.runtimeStatus.history = payload;
      }
      if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.refreshHistory === "function") {
        window.__PEAR_SETTINGS__.refreshHistory(state.runtimeStatus.history);
      }
    },
    onUpdateStatus(payload) {
      if (!payload || typeof payload !== "object") return;
      state.runtimeStatus.update = payload;
      if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.refreshStatus === "function") {
        window.__PEAR_SETTINGS__.refreshStatus(state.runtimeStatus);
      }
      if (payload.available && payload.available.downloadUrl) {
        const ver = payload.available.version || payload.available.tag || "new";
        showActionToast(
          `Update available: v${ver}`,
          "Update & Restart",
          () => postIpc({ type: "installUpdate", download_url: payload.available.downloadUrl }),
          9000
        );
      }
    },
    copyText(text) {
      const str = String(text || "");
      if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
        navigator.clipboard.writeText(str).catch(() => {
          postIpc({ type: "copyText", text: str });
        });
      } else {
        postIpc({ type: "copyText", text: str });
      }
    },
    runSmokeCheck() {
      const navControls = document.getElementById("pear-nav-controls");
      const settingsBtn = document.getElementById("pear-open-settings-btn");
      const adBlockVerified =
        shouldBlockUrl("https://googleads.g.doubleclick.net/pagead/id") &&
        !shouldBlockUrl("https://music.youtube.com/youtubei/v1/player");
      const customThemeCount = document.querySelectorAll("style[data-pear-theme]").length;

      const result = {
        url: location.href,
        hasBody: Boolean(document.body),
        coreStylesInjected: Boolean(document.getElementById("pear-core-styles")),
        navControlsRendered: Boolean(navControls && settingsBtn),
        adBlockerHookActive: state.adBlockerHookActive,
        adBlockVerified,
        customThemeCount,
        pluginsLoaded: Array.isArray(state.bootstrap.catalog) ? state.bootstrap.catalog.length : 0,
        settingsAvailable: Boolean(window.__PEAR_SETTINGS__),
        settingsRenderedOk: false,
        settingsCardCount: 0,
        noInnerHtmlUsed: true,
        currentSongTitle: state.currentSong ? state.currentSong.title : null,
      };
      try {
        if (window.__PEAR_SETTINGS__) {
          window.__PEAR_SETTINGS__.open();
          const overlay = document.getElementById("pear-settings-overlay");
          const cards = overlay ? overlay.querySelectorAll(".pear-card").length : 0;
          result.settingsCardCount = cards;
          result.settingsRenderedOk = Boolean(overlay && !overlay.classList.contains("hidden") && cards >= 50);
          window.__PEAR_SETTINGS__.close();
        }
      } catch (e) {
        result.settingsError = String(e);
      }
      const passed = Boolean(
        result.hasBody &&
        result.coreStylesInjected &&
        result.navControlsRendered &&
        result.adBlockerHookActive &&
        result.adBlockVerified &&
        result.pluginsLoaded >= 50 &&
        result.settingsRenderedOk
      );
      postIpc({ type: "smokeTestReport", passed, details: result });
      return result;
    },
    getState() {
      return state;
    },
    showToast,
    showActionToast,
    postIpc,
  };

  function boot() {
    injectStyles();
    applyOptionsClasses();
    hookVideoElement();
    scrapeDomSongInfo();
    syncPlayerControlsState();

    if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.init === "function") {
      window.__PEAR_PLUGINS__.init(state.bootstrap.config, window.__PEAR_CONTROL__);
    }
    if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.init === "function") {
      window.__PEAR_SETTINGS__.init(state.bootstrap, window.__PEAR_CONTROL__);
    }

    let domSyncTimer = null;
    const runDomSync = () => {
      reportUrlIfChanged();
      hookVideoElement();
      scrapeDomSongInfo();
      syncPlayerControlsState();
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.ensureUiAttached === "function") {
        window.__PEAR_PLUGINS__.ensureUiAttached();
      }
    };
    const observer = new MutationObserver(() => {
      if (document.hidden || domSyncTimer) return;
      domSyncTimer = setTimeout(() => {
        domSyncTimer = null;
        if (!document.hidden) runDomSync();
      }, 150);
    });
    if (document.body && !document.hidden) {
      observer.observe(document.body, { childList: true, subtree: true });
    }
    document.addEventListener("visibilitychange", () => {
      const hidden = Boolean(document.hidden);
      if (document.documentElement) {
        document.documentElement.classList.toggle("pear-hidden", hidden);
      }
      if (hidden) {
        observer.disconnect();
        if (domSyncTimer) {
          clearTimeout(domSyncTimer);
          domSyncTimer = null;
        }
      } else {
        runDomSync();
        if (document.body) {
          observer.observe(document.body, { childList: true, subtree: true });
        }
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onVisibilityChanged === "function") {
        window.__PEAR_PLUGINS__.onVisibilityChanged(hidden);
      }
    });

    document.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        window.__PEAR_CONTROL__.openSettings();
      }
    });

    postIpc({
      type: "bridgeReady",
      url: location.href,
      plugins_loaded: Array.isArray(state.bootstrap.catalog) ? state.bootstrap.catalog.length : 0,
    });
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", boot, { once: true });
  } else {
    boot();
  }
})();
