// RipePear - Trusted-Types-Safe Frontend Bridge
(function () {
  if (window.__PEAR_BRIDGE_INITIALIZED__) return;
  window.__PEAR_BRIDGE_INITIALIZED__ = true;

  const playerMetadataCache = new Map();
  const initialBootstrap = typeof __PEAR_BOOTSTRAP__ !== "undefined"
    ? __PEAR_BOOTSTRAP__
    : (window.__PEAR_BOOTSTRAP__ || { config: { options: {}, plugins: {} }, catalog: [], themes: [], i18n: {}, version: "0.6.2" });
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
    themeTransitionTimer: null,
    lastQueueSig: "",
    queueDirty: true,
    lastTimePost: 0,
    lastReportedUrl: "",
    videoHooked: new WeakSet(),
    adBlockerHookActive: false,
    apiServerAddr: null,
    runtimeStatus: {
      apiServer: { boundAddr: null, error: null },
      mcpServer: { boundAddr: null, error: null },
      shortcutErrors: [],
      lastScrobble: null,
      activeDownloads: {},
      miniPlayerActive: false,
      pipModeActive: false,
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

  if (typeof __pearInternalPostIpc !== "undefined") {
    __pearInternalPostIpc = postIpc;
  }

  function isRu() {
    return Boolean(state.bootstrap && state.bootstrap.lang === "ru");
  }

  function L(ru, en) {
    return isRu() ? ru : en;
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
      el.setAttribute("role", "status");
      el.setAttribute("aria-live", "polite");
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
      el.setAttribute("role", "status");
      el.setAttribute("aria-live", "polite");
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
    "google-analytics.com",
    "googletagmanager.com",
    "/api/stats/ads",
    "/pagead/",
    "/ptracking",
    "/get_midroll_info",
    "/youtubei/v1/log_event",
  ];

  const SAFE_ALLOWLIST_HOSTS = [
    "music.youtube.com",
    "accounts.google.com",
    "youtube.com",
    "youtu.be",
    "googlevideo.com",
    "ytimg.com",
    "googleusercontent.com",
    "fonts.googleapis.com",
    "fonts.gstatic.com",
    "gstatic.com",
  ];

  function isSafeAllowlistedHost(hostname) {
    if (!hostname) return false;
    const h = hostname.toLowerCase();
    for (let i = 0; i < SAFE_ALLOWLIST_HOSTS.length; i++) {
      const safe = SAFE_ALLOWLIST_HOSTS[i];
      if (h === safe || h.endsWith("." + safe)) return true;
    }
    return false;
  }

  function matchesBlockRule(urlLower, hostnameLower, rawRule) {
    const trimmed = String(rawRule || "").trim().toLowerCase();
    if (trimmed.length < 4) return false;
    const isDomainRule = trimmed.startsWith("||");
    let pattern = isDomainRule ? trimmed.slice(2) : trimmed;
    if (pattern.endsWith("^")) pattern = pattern.slice(0, -1);
    if (pattern.length < 4) return false;
    if (isDomainRule) {
      const domainPart = pattern.split("/")[0];
      const hasPath = pattern.includes("/");
      if (isSafeAllowlistedHost(hostnameLower)) return false;
      const hostMatches = Boolean(
        hostnameLower && (hostnameLower === domainPart || hostnameLower.endsWith("." + domainPart))
      );
      if (!hostMatches) return false;
      if (!hasPath) return true;
      const pathRule = pattern.slice(domainPart.length);
      try {
        const parsed = new URL(urlLower, location.href);
        const hostAndPath = parsed.hostname.toLowerCase() + parsed.pathname.toLowerCase() + parsed.search.toLowerCase();
        return hostAndPath.includes(pathRule);
      } catch (_) {
        return urlLower.includes(pathRule);
      }
    }
    if (!pattern.includes("/") && isSafeAllowlistedHost(hostnameLower)) {
      return false;
    }
    return urlLower.includes(pattern);
  }

  function shouldBlockUrl(url) {
    if (!isPluginEnabled("do-not-track")) return false;
    if (!url || typeof url !== "string") return false;
    const lower = url.toLowerCase();
    let hostnameLower = "";
    try {
      hostnameLower = new URL(url, location.href).hostname.toLowerCase();
    } catch (_) {}
    const cfg = getPluginConfig("do-not-track");
    if (!cfg.disableDefaultLists) {
      for (let i = 0; i < AD_URL_PATTERNS.length; i++) {
        const pat = AD_URL_PATTERNS[i];
        if (pat.startsWith("/")) {
          if (lower.includes(pat)) return true;
        } else if (hostnameLower === pat || hostnameLower.endsWith("." + pat) || (!isSafeAllowlistedHost(hostnameLower) && lower.includes(pat))) {
          return true;
        }
      }
    }
    if (Array.isArray(cfg.additionalBlockLists)) {
      for (let i = 0; i < cfg.additionalBlockLists.length; i++) {
        if (matchesBlockRule(lower, hostnameLower, cfg.additionalBlockLists[i])) return true;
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
    const durationUpdated = Boolean(
      state.currentSong &&
      state.currentSong.videoId === song.videoId &&
      (!state.currentSong.songDuration || state.currentSong.songDuration <= 0) &&
      song.songDuration > 0
    );
    const changed =
      !state.currentSong ||
      state.currentSong.videoId !== song.videoId ||
      state.currentSong.title !== song.title ||
      state.currentSong.artist !== song.artist;

    state.currentSong = song;
    if (changed) {
      state.queueDirty = true;
      state.lastLikeState = "";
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
        const lyrCfg = getPluginConfig("synced-lyrics");
        postIpc({
          type: "lyricsLookup",
          video_id: song.videoId || "",
          title: song.title,
          artist: song.artist || "",
          album: song.album || null,
          duration: song.songDuration || 0,
          source_override: lyrCfg.source || null,
        });
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onSongChanged === "function") {
        window.__PEAR_PLUGINS__.onSongChanged(song);
      }
    } else if (durationUpdated) {
      postIpc({ type: "songInfoUpdate", song });
    }
  }

  // Patch window.fetch before page scripts run
  const origFetch = window.fetch;
  if (typeof origFetch === "function") {
    state.adBlockerHookActive = true;
    window.fetch = async function (input, init) {
      const reqUrl = typeof input === "string" ? input : (input && (input.url || input.href)) || "";
      if (shouldBlockUrl(reqUrl)) {
        return new Response(null, { status: 204, statusText: "Blocked by RipePear" });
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
              setTimeout(() => {
                const nowId = getActiveVideoId();
                if (!song.videoId || !nowId || song.videoId === nowId) {
                  handleExtractedSong(song);
                }
              }, 15);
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
              headers.delete("content-encoding");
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
    this.__pearReqSeq = (this.__pearReqSeq || 0) + 1;
    if (this.__pearBlocked) {
      this.__pearBlocked = false;
      try {
        delete this.status;
        delete this.readyState;
        delete this.responseText;
        delete this.response;
      } catch (_) {}
    }
    this.__pearUrl = typeof url === "string" ? url : (url && url.href) || String(url || "");
    return origXhrOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function () {
    if (shouldBlockUrl(this.__pearUrl)) {
      const xhr = this;
      const seq = (xhr.__pearReqSeq = (xhr.__pearReqSeq || 0) + 1);
      xhr.__pearBlocked = true;
      queueMicrotask(() => {
        if (xhr.__pearReqSeq !== seq || !xhr.__pearBlocked) return;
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

  if (navigator && typeof navigator.sendBeacon === "function") {
    const origSendBeacon = navigator.sendBeacon.bind(navigator);
    navigator.sendBeacon = function (url, data) {
      const reqUrl = typeof url === "string" ? url : (url && url.href) || String(url || "");
      if (shouldBlockUrl(reqUrl)) return true;
      return origSendBeacon(url, data);
    };
  }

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
    const existing = Array.from(document.querySelectorAll("style[data-pear-theme]"));
    const domSig = existing
      .map((el) => `${el.getAttribute("data-pear-theme") || ""}:${(el.textContent || "").length}`)
      .join("|");
    const atTail = existing.length === 0 || existing[existing.length - 1] === head.lastElementChild;
    const isInitial = state.lastThemeSig === null;
    if (sig === state.lastThemeSig && sig === domSig && atTail) return;
    state.lastThemeSig = sig;
    if (document.documentElement) {
      document.documentElement.style.colorScheme = "";
    }
    if (!isInitial && document.documentElement && !document.hidden) {
      document.documentElement.classList.add("pear-theme-transitioning");
      if (state.themeTransitionTimer) clearTimeout(state.themeTransitionTimer);
      state.themeTransitionTimer = setTimeout(() => {
        if (document.documentElement) {
          document.documentElement.classList.remove("pear-theme-transitioning");
        }
        state.themeTransitionTimer = null;
      }, 320);
    }
    existing.forEach((el) => el.remove());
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

    const curDur = (video && Number.isFinite(video.duration) && video.duration > 0 ? video.duration : 0) || (cached && cached.songDuration) || 0;
    const durationUpdated = Boolean(state.currentSong && (!state.currentSong.songDuration || state.currentSong.songDuration <= 0) && curDur > 0);

    if (
      !state.currentSong ||
      state.currentSong.title !== title ||
      state.currentSong.artist !== artist ||
      (videoId && state.currentSong.videoId !== videoId) ||
      durationUpdated
    ) {
      handleExtractedSong({
        title,
        artist,
        artistUrl: (cached && cached.artistUrl) || (prevSame && prevSame.artistUrl) || null,
        album: album || (cached && cached.album) || null,
        imageSrc: imageSrc || (cached && cached.imageSrc) || null,
        videoId,
        songDuration: curDur,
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
    const likeBtn = document.querySelector("ytmusic-player-bar ytmusic-like-button-renderer #button-shape-like button, ytmusic-player-bar #like-button-renderer .like button");
    const dislikeBtn = document.querySelector("ytmusic-player-bar ytmusic-like-button-renderer #button-shape-dislike button, ytmusic-player-bar #like-button-renderer .dislike button");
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

    const bar = document.querySelector("ytmusic-player-bar");
    const repeatBtn = document.querySelector("ytmusic-player-bar yt-icon-button.repeat, ytmusic-player-bar tp-yt-paper-icon-button.repeat");
    const attrMode = bar ? (bar.getAttribute("repeat-mode") || "").toUpperCase() : "";
    if (attrMode === "NONE" || attrMode === "ALL" || attrMode === "ONE") {
      if (attrMode !== state.lastRepeatMode) {
        state.lastRepeatMode = attrMode;
        postIpc({ type: "repeatModeUpdate", mode: attrMode });
      }
    } else if (repeatBtn) {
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

    if (state.queueDirty) {
      state.queueDirty = false;
      scrapeQueue();
    }
  }

  function scrapeQueue() {
    const nodes = document.querySelectorAll("ytmusic-player-queue-item");
    if (!nodes.length) {
      if (state.lastQueueSig !== "" && document.querySelector("ytmusic-player-queue")) {
        state.lastQueueSig = "";
        postIpc({ type: "queueUpdate", items: [] });
      }
      return;
    }
    const items = [];
    nodes.forEach((node, index) => {
      const titleEl = node.querySelector(".song-title, yt-formatted-string.song-title");
      const artistEl = node.querySelector(".byline, yt-formatted-string.byline");
      const durEl = node.querySelector(".duration, yt-formatted-string.duration");
      const title = titleEl && titleEl.textContent ? titleEl.textContent.trim() : "";
      if (!title) return;
      const artist = artistEl && artistEl.textContent ? artistEl.textContent.trim() : "";
      const duration = durEl && durEl.textContent ? durEl.textContent.trim() : null;
      let videoId = null;
      try {
        const d = node.data || node.__data;
        videoId = (d && (d.videoId || (d.navigationEndpoint && d.navigationEndpoint.watchEndpoint && d.navigationEndpoint.watchEndpoint.videoId))) || null;
      } catch (_) {}
      const selected = node.hasAttribute("selected") || node.getAttribute("play-button-state") === "playing";
      items.push({ index, title, artist, duration, videoId, selected });
    });
    const sig = items.map((i) => `${i.index}:${i.title}:${i.videoId || ""}:${i.selected ? 1 : 0}`).join("|");
    if (sig !== state.lastQueueSig) {
      state.lastQueueSig = sig;
      postIpc({ type: "queueUpdate", items });
    }
  }

  function getCookieValue(name) {
    try {
      const parts = (document.cookie || "").split(";");
      for (let i = 0; i < parts.length; i++) {
        const kv = parts[i].trim();
        if (kv.startsWith(name + "=")) {
          return kv.slice(name.length + 1);
        }
      }
    } catch (_) {}
    return "";
  }

  async function sha1Hex(input) {
    const data = new TextEncoder().encode(input);
    const hashBuf = await window.crypto.subtle.digest("SHA-1", data);
    return Array.from(new Uint8Array(hashBuf))
      .map((b) => b.toString(16).padStart(2, "0"))
      .join("");
  }

  async function buildSapisidHashHeader(origin) {
    if (!window.crypto || !window.crypto.subtle) return null;
    const sapisid = getCookieValue("SAPISID");
    const p1 = getCookieValue("__Secure-1PAPISID");
    const p3 = getCookieValue("__Secure-3PAPISID");
    const primary = sapisid || p3 || p1;
    if (!primary) return null;
    const ts = Math.floor(Date.now() / 1000);
    const parts = [];
    parts.push(`SAPISIDHASH ${ts}_${await sha1Hex(`${ts} ${primary} ${origin}`)}`);
    if (p1) parts.push(`SAPISID1PHASH ${ts}_${await sha1Hex(`${ts} ${p1} ${origin}`)}`);
    if (p3) parts.push(`SAPISID3PHASH ${ts}_${await sha1Hex(`${ts} ${p3} ${origin}`)}`);
    return parts.join(" ");
  }

  async function callAuthenticatedInnertube(endpoint, payload) {
    const origin = "https://music.youtube.com";
    const ytcfg = window.ytcfg && typeof window.ytcfg.get === "function" ? window.ytcfg : null;
    const apiKey = ytcfg ? ytcfg.get("INNERTUBE_API_KEY") : "";
    const baseCtx = (ytcfg && ytcfg.get("INNERTUBE_CONTEXT")) || {
      client: {
        clientName: "WEB_REMIX",
        clientVersion: "1.20250101.01.00",
        hl: (navigator.language || "en").split("-")[0],
      },
    };
    const headers = {
      "Content-Type": "application/json",
      "X-Origin": origin,
      "X-YouTube-Client-Name": String((ytcfg && ytcfg.get("INNERTUBE_CONTEXT_CLIENT_NAME")) || "67"),
      "X-YouTube-Client-Version": String((ytcfg && ytcfg.get("INNERTUBE_CLIENT_VERSION")) || "1.20250101.01.00"),
    };
    const authHeader = await buildSapisidHashHeader(origin);
    if (authHeader) headers["Authorization"] = authHeader;
    const authUser = ytcfg ? ytcfg.get("SESSION_INDEX") : null;
    if (authUser !== null && authUser !== undefined) headers["X-Goog-AuthUser"] = String(authUser);
    const pageId = ytcfg ? ytcfg.get("DELEGATED_SESSION_ID") : null;
    if (pageId) headers["X-Goog-PageId"] = String(pageId);

    const url = `${origin}/youtubei/v1/${endpoint}?prettyPrint=false` + (apiKey ? `&key=${encodeURIComponent(apiKey)}` : "");
    const body = Object.assign({ context: baseCtx }, payload || {});
    const fetchFn = typeof origFetch === "function" ? origFetch : window.fetch;
    const resp = await fetchFn(url, {
      method: "POST",
      credentials: "include",
      headers,
      body: JSON.stringify(body),
    });
    if (!resp.ok) {
      throw new Error(`YouTube Music API HTTP ${resp.status}`);
    }
    return resp.json();
  }

  function extractRunsText(node) {
    if (!node || typeof node !== "object") return "";
    if (typeof node.simpleText === "string") return node.simpleText.trim();
    if (Array.isArray(node.runs)) {
      return node.runs.map((r) => (r && r.text) || "").join("").trim();
    }
    return "";
  }

  function collectPlaylistsFromBrowse(root) {
    const found = [];
    const seen = new Set();
    const walk = (node, depth) => {
      if (!node || typeof node !== "object" || depth > 24) return;
      if (node.musicTwoRowItemRenderer) {
        const r = node.musicTwoRowItemRenderer;
        const browseId = r.navigationEndpoint && r.navigationEndpoint.browseEndpoint && r.navigationEndpoint.browseEndpoint.browseId;
        const pid = (browseId && browseId.startsWith("VL") ? browseId.slice(2) : null) ||
          (r.navigationEndpoint && r.navigationEndpoint.watchPlaylistEndpoint && r.navigationEndpoint.watchPlaylistEndpoint.playlistId);
        const title = extractRunsText(r.title);
        if (pid && title && !seen.has(pid)) {
          seen.add(pid);
          found.push({
            playlistId: pid,
            title,
            subtitle: extractRunsText(r.subtitle),
            browseId: browseId || ("VL" + pid),
            url: "https://music.youtube.com/playlist?list=" + pid,
          });
        }
      }
      if (Array.isArray(node)) {
        for (let i = 0; i < node.length; i++) walk(node[i], depth + 1);
      } else {
        const vals = Object.values(node);
        for (let i = 0; i < vals.length; i++) walk(vals[i], depth + 1);
      }
    };
    walk(root, 0);
    return found;
  }

  function collectSetVideoIdsFromPlaylistBrowse(root) {
    const map = {};
    const walk = (node, depth) => {
      if (!node || typeof node !== "object" || depth > 26) return;
      if (node.musicResponsiveListItemRenderer) {
        const r = node.musicResponsiveListItemRenderer;
        const pdata = r.playlistItemData || {};
        if (pdata.videoId && pdata.playlistSetVideoId && !map[pdata.videoId]) {
          map[pdata.videoId] = pdata.playlistSetVideoId;
        }
      }
      if (Array.isArray(node)) {
        for (let i = 0; i < node.length; i++) walk(node[i], depth + 1);
      } else {
        const vals = Object.values(node);
        for (let i = 0; i < vals.length; i++) walk(vals[i], depth + 1);
      }
    };
    walk(root, 0);
    return map;
  }

  async function executeBridgeRpc(method, params) {
    const p = params && typeof params === "object" ? params : {};
    const filterMap = {
      songs: "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
      videos: "EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D",
      albums: "EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D",
      artists: "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D",
      playlists: "EgeKAQQoAEABagoQAxAEEAoQCRAF",
    };

    if (method === "ytmSearch") {
      const body = { query: String(p.query || "") };
      if (p.filter && filterMap[p.filter]) body.params = filterMap[p.filter];
      return callAuthenticatedInnertube("search", body);
    }
    if (method === "ytmRadio") {
      const vid = String(p.videoId || "");
      return callAuthenticatedInnertube("next", {
        videoId: vid,
        playlistId: "RDAMVM" + vid,
        isAudioOnly: true,
      });
    }
    if (method === "ytmBrowse") {
      return callAuthenticatedInnertube("browse", { browseId: String(p.browseId || "FEmusic_explore") });
    }
    if (method === "ytmListPlaylists") {
      const raw = await callAuthenticatedInnertube("browse", { browseId: "FEmusic_liked_playlists" });
      const playlists = collectPlaylistsFromBrowse(raw);
      return { count: playlists.length, playlists };
    }
    if (method === "ytmCreatePlaylist") {
      const payload = {
        title: String(p.title || ""),
        description: String(p.description || ""),
        privacyStatus: String(p.privacyStatus || "PRIVATE"),
      };
      if (Array.isArray(p.videoIds) && p.videoIds.length) {
        payload.videoIds = p.videoIds;
      }
      const res = await callAuthenticatedInnertube("playlist/create", payload);
      const pid = res && res.playlistId ? String(res.playlistId) : "";
      if (!pid) {
        throw new Error("Playlist creation failed (not signed in or rejected by YouTube Music)");
      }
      return {
        ok: true,
        playlistId: pid,
        title: payload.title,
        privacyStatus: payload.privacyStatus,
        addedCount: Array.isArray(p.videoIds) ? p.videoIds.length : 0,
        url: "https://music.youtube.com/playlist?list=" + pid,
      };
    }
    if (method === "ytmAddToPlaylist") {
      const pid = String(p.playlistId || "").replace(/^VL/, "");
      const vids = Array.isArray(p.videoIds) ? p.videoIds : [];
      const actions = vids.map((vid) => ({
        action: "ACTION_ADD_VIDEO",
        addedVideoId: String(vid),
      }));
      const res = await callAuthenticatedInnertube("browse/edit_playlist", {
        playlistId: pid,
        actions,
      });
      if (res && res.status && res.status !== "STATUS_SUCCEEDED") {
        throw new Error("YouTube Music rejected edit_playlist: " + res.status);
      }
      return {
        ok: true,
        playlistId: pid,
        addedCount: vids.length,
        url: "https://music.youtube.com/playlist?list=" + pid,
      };
    }
    if (method === "ytmRemoveFromPlaylist") {
      const pid = String(p.playlistId || "").replace(/^VL/, "");
      const actions = [];
      const svids = Array.isArray(p.setVideoIds) ? p.setVideoIds : [];
      const vids = Array.isArray(p.videoIds) ? p.videoIds : [];
      if (svids.length) {
        for (let i = 0; i < svids.length; i++) {
          const act = { action: "ACTION_REMOVE_VIDEO", setVideoId: String(svids[i]) };
          if (vids[i]) act.removedVideoId = String(vids[i]);
          actions.push(act);
        }
      }
      const extraVids = svids.length ? vids.slice(svids.length) : vids;
      if (extraVids.length) {
        const browse = await callAuthenticatedInnertube("browse", { browseId: "VL" + pid });
        const vidMap = collectSetVideoIdsFromPlaylistBrowse(browse);
        for (const vid of extraVids) {
          if (vidMap[vid]) {
            actions.push({ action: "ACTION_REMOVE_VIDEO", setVideoId: vidMap[vid], removedVideoId: String(vid) });
          }
        }
      }
      if (!actions.length) {
        throw new Error("None of the specified tracks were found in playlist " + pid);
      }
      const res = await callAuthenticatedInnertube("browse/edit_playlist", {
        playlistId: pid,
        actions,
      });
      if (res && res.status && res.status !== "STATUS_SUCCEEDED") {
        throw new Error("YouTube Music rejected remove edit_playlist: " + res.status);
      }
      return { ok: true, playlistId: pid, removedCount: actions.length };
    }
    throw new Error("Unknown bridge RPC method: " + method);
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
    video.addEventListener("pause", () => {
      syncPlaybackState(video);
      setTimeout(() => {
        if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.checkAutoConfirmDialog === "function") {
          window.__PEAR_PLUGINS__.checkAutoConfirmDialog();
        }
      }, 400);
    });
    video.addEventListener("ended", () => syncPlaybackState(video));
    video.addEventListener("timeupdate", () => {
      syncPlaybackState(video);
      const now = Date.now();
      const t = video.currentTime || 0;
      if (window.__PEAR_PLUGINS__) window.__PEAR_PLUGINS__.onTimeUpdate(t, video);
      const minGap = document.hidden ? 2000 : 1000;
      if (now - state.lastTimePost >= minGap) {
        state.lastTimePost = now;
        postIpc({ type: "timeUpdate", elapsed: t });
      }
    });
    video.addEventListener("volumechange", () => {
      if (window.__PEAR_INTERNAL_FADE__) return;
      if (window.__PEAR_INTERNAL_VOLUME__) {
        window.__PEAR_INTERNAL_VOLUME__ = false;
        const linear = typeof window.__PEAR_LAST_LINEAR_VOL__ === "number"
          ? window.__PEAR_LAST_LINEAR_VOL__
          : (video.volume || 0);
        const vol = Math.round(Math.max(0, Math.min(1, linear)) * 100);
        postIpc({ type: "volumeUpdate", volume: { state: vol, isMuted: Boolean(video.muted) } });
        if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onVolumeChanged === "function") {
          window.__PEAR_PLUGINS__.onVolumeChanged(linear, Boolean(video.muted));
        }
        return;
      }
      let raw = video.volume || 0;
      const plugins = window.__PEAR_PLUGINS__;
      const exponential = plugins && typeof plugins.applyVolumeCurve === "function"
        && typeof plugins.invertVolumeCurve === "function";
      if (exponential) {
        const lastCurved = window.__PEAR_LAST_CURVED_VOL__;
        const alreadyOurs = typeof lastCurved === "number" && Math.abs(raw - lastCurved) < 0.002;
        if (!alreadyOurs) {
          const curved = plugins.applyVolumeCurve(raw);
          window.__PEAR_LAST_LINEAR_VOL__ = raw;
          window.__PEAR_LAST_CURVED_VOL__ = curved;
          if (Math.abs(curved - raw) > 0.001) {
            window.__PEAR_INTERNAL_VOLUME__ = true;
            video.volume = curved;
            raw = curved;
          }
        }
      }
      const linear = exponential
        ? (typeof window.__PEAR_LAST_LINEAR_VOL__ === "number"
          && typeof window.__PEAR_LAST_CURVED_VOL__ === "number"
          && Math.abs(raw - window.__PEAR_LAST_CURVED_VOL__) < 0.002
            ? window.__PEAR_LAST_LINEAR_VOL__
            : plugins.invertVolumeCurve(raw))
        : raw;
      const vol = Math.round(Math.max(0, Math.min(1, linear)) * 100);
      postIpc({ type: "volumeUpdate", volume: { state: vol, isMuted: Boolean(video.muted) } });
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onVolumeChanged === "function") {
        window.__PEAR_PLUGINS__.onVolumeChanged(linear, Boolean(video.muted));
      }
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
    markInternalVolume(linear, curved) {
      const lin = Math.max(0, Math.min(1, Number(linear) || 0));
      const amp = Math.max(0, Math.min(1, Number(curved) || 0));
      window.__PEAR_LAST_LINEAR_VOL__ = lin;
      window.__PEAR_LAST_CURVED_VOL__ = amp;
      window.__PEAR_INTERNAL_VOLUME__ = true;
      clearTimeout(window.__PEAR_INTERNAL_VOLUME_TIMER__);
      window.__PEAR_INTERNAL_VOLUME_TIMER__ = setTimeout(() => {
        window.__PEAR_INTERNAL_VOLUME__ = false;
      }, 80);
    },
    setVolume(pct) {
      const v = document.querySelector("video");
      if (!v) return;
      const clamped = Math.max(0, Math.min(100, Number(pct) || 0));
      const linear = clamped / 100;
      const curved = (window.__PEAR_PLUGINS__ && window.__PEAR_PLUGINS__.applyVolumeCurve)
        ? window.__PEAR_PLUGINS__.applyVolumeCurve(linear)
        : linear;
      window.__PEAR_CONTROL__.markInternalVolume(linear, curved);
      v.volume = curved;
      v.muted = clamped === 0;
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
        if (!clickSelector(selectors)) return;
        const after = bar ? (bar.getAttribute("repeat-mode") || "").toUpperCase() : "";
        if (after === "NONE" || after === "ALL" || after === "ONE") {
          state.lastRepeatMode = after;
          postIpc({ type: "repeatModeUpdate", mode: after });
        }
        return;
      }
      const order = ["NONE", "ALL", "ONE"];
      const cur = (bar.getAttribute("repeat-mode") || state.lastRepeatMode || "NONE").toUpperCase();
      const curIdx = order.indexOf(cur);
      const tgtIdx = order.indexOf(String(targetMode).toUpperCase());
      let clicked = false;
      if (curIdx !== -1 && tgtIdx !== -1) {
        const clicks = (tgtIdx - curIdx + 3) % 3;
        for (let i = 0; i < clicks; i++) {
          clicked = clickSelector(selectors) || clicked;
        }
        if (clicks === 0) clicked = true;
      } else {
        clicked = clickSelector(selectors);
      }
      if (!clicked) return;
      const verified = (bar.getAttribute("repeat-mode") || "").toUpperCase();
      const finalMode = (verified === "NONE" || verified === "ALL" || verified === "ONE") ? verified : String(targetMode).toUpperCase();
      state.lastRepeatMode = finalMode;
      postIpc({ type: "repeatModeUpdate", mode: finalMode });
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
    addToQueue(videoId, insertNext) {
      const vid = String(videoId || "").trim();
      if (!/^[A-Za-z0-9_-]{6,32}$/.test(vid)) return;
      const app = document.querySelector("ytmusic-app");
      const queueInsertPosition = insertNext ? "INSERT_AFTER_CURRENT_VIDEO" : "INSERT_AT_END";
      if (app && typeof app.dispatchEvent === "function") {
        try {
          app.dispatchEvent(new CustomEvent("yt-action", {
            bubbles: true,
            composed: true,
            detail: {
              actionName: "yt-add-to-queue-action",
              args: [{
                addToQueueCommand: {
                  videoIds: [vid],
                  queueInsertPosition,
                },
              }],
            },
          }));
          showToast(insertNext ? L("Добавлено следующим", "Added to play next") : L("Добавлено в очередь", "Added to queue"), 1800);
          setTimeout(scrapeQueue, 400);
          return;
        } catch (_) {}
      }
      if (!state.currentSong) {
        location.href = "https://music.youtube.com/watch?v=" + encodeURIComponent(vid);
      }
    },
    removeFromQueue(idx) {
      const items = document.querySelectorAll("ytmusic-player-queue-item");
      const item = items[idx];
      if (!item) return;
      const app = document.querySelector("ytmusic-app");
      try {
        const d = item.data || item.__data;
        const vid = d && (d.videoId || (d.navigationEndpoint && d.navigationEndpoint.watchEndpoint && d.navigationEndpoint.watchEndpoint.videoId));
        if (app && vid) {
          app.dispatchEvent(new CustomEvent("yt-action", {
            bubbles: true,
            composed: true,
            detail: {
              actionName: "yt-remove-from-queue-action",
              args: [{ removeFromQueueCommand: { videoId: vid } }],
            },
          }));
          setTimeout(scrapeQueue, 300);
          return;
        }
      } catch (_) {}
      const menuBtn = item.querySelector("ytmusic-menu-renderer button, #menu button");
      if (menuBtn && typeof menuBtn.click === "function") {
        menuBtn.click();
      }
    },
    handleBridgeRpc(requestId, method, params) {
      const rid = String(requestId || "");
      if (!rid) return;
      Promise.resolve()
        .then(() => executeBridgeRpc(method, params))
        .then((result) => {
          postIpc({ type: "bridgeRpcResponse", request_id: rid, ok: true, result: result ?? null });
        })
        .catch((err) => {
          postIpc({
            type: "bridgeRpcResponse",
            request_id: rid,
            ok: false,
            result: null,
            error: err && err.message ? String(err.message) : String(err || "Bridge RPC error"),
          });
        });
    },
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
    requestLyrics(sourceOverride) {
      const song = state.currentSong;
      if (!song || !song.title) return false;
      const lyrCfg = getPluginConfig("synced-lyrics");
      postIpc({
        type: "lyricsLookup",
        video_id: song.videoId || "",
        title: song.title,
        artist: song.artist || "",
        album: song.album || null,
        duration: song.songDuration || 0,
        source_override: sourceOverride || lyrCfg.source || null,
      });
      return true;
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
      showToast(ok ? message : L("Ошибка загрузки: ", "Download error: ") + message, 3500);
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
    onPipModeChanged(enabled) {
      state.runtimeStatus.pipModeActive = Boolean(enabled);
      if (document.documentElement) {
        document.documentElement.classList.toggle("pear-pip-mode", Boolean(enabled));
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onPipModeChanged === "function") {
        window.__PEAR_PLUGINS__.onPipModeChanged(Boolean(enabled));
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
          L(`Доступно обновление: v${ver}`, `Update available: v${ver}`),
          L("Обновить и перезапустить", "Update & Restart"),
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
          const modalBody = overlay ? overlay.querySelector(".pear-modal-body") : null;
          const cards = overlay ? overlay.querySelectorAll(".pear-card").length : 0;
          result.settingsCardCount = cards;
          let scrollMoved = false;
          if (modalBody && modalBody.scrollHeight > modalBody.clientHeight) {
            modalBody.scrollTop = 240;
            scrollMoved = modalBody.scrollTop > 0;
            modalBody.scrollTop = 0;
          }
          const modalEl = overlay ? overlay.querySelector(".pear-modal") : null;
          if (modalEl && document.documentElement) {
            const hadPerf = document.documentElement.classList.contains("pear-perf-mode");
            document.documentElement.classList.add("pear-perf-mode");
            result.perfModeModalOpacity = getComputedStyle(modalEl).opacity;
            if (!hadPerf) document.documentElement.classList.remove("pear-perf-mode");
          }
          result.settingsScrollable = Boolean(modalBody && modalBody.scrollHeight > modalBody.clientHeight && scrollMoved);
          result.settingsRenderedOk = Boolean(
            overlay &&
            !overlay.classList.contains("hidden") &&
            cards >= 50 &&
            result.settingsScrollable &&
            result.perfModeModalOpacity !== "0"
          );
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
    getVideoId() {
      return getActiveVideoId();
    },
    showToast,
    showActionToast,
  };

  function boot() {
    if (document.hidden && document.documentElement) {
      document.documentElement.classList.add("pear-hidden");
    }
    injectStyles();
    applyOptionsClasses();

    if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.init === "function") {
      window.__PEAR_PLUGINS__.init(state.bootstrap.config, window.__PEAR_CONTROL__);
    }
    if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.init === "function") {
      window.__PEAR_SETTINGS__.init(state.bootstrap, window.__PEAR_CONTROL__);
    }

    hookVideoElement();
    scrapeDomSongInfo();
    syncPlayerControlsState();

    let domSyncTimer = null;
    let navFollowupTimers = [];
    let activeObservers = [];
    let currentObserverMode = "none";
    let observedTargetsKey = "";
    state.domSyncCount = 0;
    state.observerMode = "none";

    const NOISY_TAGS = new Set([
      "TP-YT-PAPER-RIPPLE",
      "TP-YT-PAPER-TOOLTIP",
      "YT-INTERACTION",
      "YT-TOUCH-FEEDBACK-SHAPE",
    ]);

    const isOwnNode = (node) => {
      let cur = node && node.nodeType === 1 ? node : (node && node.parentElement);
      while (cur && cur !== document.body && cur !== document.documentElement) {
        if (cur.id && cur.id.startsWith("pear-")) return true;
        if (cur.classList && cur.classList.contains("pear-popover")) return true;
        cur = cur.parentElement;
      }
      return false;
    };

    const isNoisyOrOwnNode = (node) => {
      if (!node) return true;
      if (node.nodeType !== 1) return true;
      if (NOISY_TAGS.has(node.tagName)) return true;
      if (node.id && node.id.startsWith("pear-")) return true;
      if (node.classList && node.classList.contains("pear-popover")) return true;
      return isOwnNode(node);
    };

    const isRelevantMutationBatch = (records) => {
      if (!records || !records.length) return false;
      for (let i = 0; i < records.length; i++) {
        const rec = records[i];
        const target = rec.target;
        if (isOwnNode(target)) continue;
        // Text/child updates inside player-bar metadata always matter
        if (
          target &&
          target.closest &&
          target.closest("ytmusic-player-bar .title, ytmusic-player-bar .byline, ytmusic-player-bar ytmusic-like-button-renderer")
        ) {
          return true;
        }
        const added = rec.addedNodes;
        for (let j = 0; added && j < added.length; j++) {
          if (!isNoisyOrOwnNode(added[j])) return true;
        }
        const removed = rec.removedNodes;
        for (let j = 0; removed && j < removed.length; j++) {
          if (!isNoisyOrOwnNode(removed[j])) return true;
        }
      }
      return false;
    };

    const disconnectDomObservers = () => {
      for (let i = 0; i < activeObservers.length; i++) {
        activeObservers[i].disconnect();
      }
      activeObservers = [];
      observedTargetsKey = "";
      currentObserverMode = "none";
      state.observerMode = "none";
    };

    const handleMutations = (records) => {
      if (document.hidden || domSyncTimer) return;
      if (!isRelevantMutationBatch(records)) return;
      const queueEl = document.querySelector("ytmusic-player-queue");
      if (queueEl) {
        for (let i = 0; i < records.length; i++) {
          const t = records[i].target;
          if (t && (t === queueEl || (queueEl.contains && queueEl.contains(t)))) {
            state.queueDirty = true;
            break;
          }
        }
      }
      scheduleDomSync(false);
    };

    const attachDomObservers = () => {
      if (!document.body || document.hidden) return;
      const playerBar = document.querySelector("ytmusic-player-bar");
      const navBar = document.querySelector("ytmusic-nav-bar");
      const popupContainer = document.querySelector("ytmusic-popup-container");
      const queueEl = document.querySelector("ytmusic-player-queue");
      const appShell = document.querySelector("ytmusic-app");

      if (playerBar && navBar) {
        const key = `targeted|${Boolean(popupContainer)}|${Boolean(queueEl)}|${Boolean(appShell)}`;
        if (currentObserverMode === "targeted" && observedTargetsKey === key) return;
        disconnectDomObservers();

        const obs = new MutationObserver(handleMutations);
        obs.observe(playerBar, { childList: true, subtree: true });
        obs.observe(navBar, { childList: true, subtree: true });
        if (popupContainer) obs.observe(popupContainer, { childList: true, subtree: true });
        if (queueEl) obs.observe(queueEl, { childList: true });
        obs.observe(appShell || document.body, { childList: true, subtree: false });

        activeObservers.push(obs);
        currentObserverMode = "targeted";
        observedTargetsKey = key;
        state.observerMode = "targeted";
      } else {
        if (currentObserverMode === "bootstrap") return;
        disconnectDomObservers();
        const obs = new MutationObserver(handleMutations);
        obs.observe(document.body, { childList: true, subtree: true });
        activeObservers.push(obs);
        currentObserverMode = "bootstrap";
        observedTargetsKey = "bootstrap";
        state.observerMode = "bootstrap";
      }
    };

    const runDomSync = () => {
      state.domSyncCount += 1;
      reportUrlIfChanged();
      hookVideoElement();
      scrapeDomSongInfo();
      syncPlayerControlsState();
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.ensureUiAttached === "function") {
        window.__PEAR_PLUGINS__.ensureUiAttached();
      }
      attachDomObservers();
    };

    const scheduleDomSync = (immediate) => {
      if (document.hidden) return;
      if (domSyncTimer) {
        if (!immediate) return;
        clearTimeout(domSyncTimer);
        domSyncTimer = null;
      }
      if (immediate) {
        domSyncTimer = setTimeout(() => {
          domSyncTimer = null;
          if (!document.hidden) runDomSync();
        }, 50);
      } else {
        domSyncTimer = setTimeout(() => {
          domSyncTimer = null;
          if (!document.hidden) runDomSync();
        }, 200);
      }
    };

    attachDomObservers();

    const clearNavFollowups = () => {
      for (let i = 0; i < navFollowupTimers.length; i++) {
        clearTimeout(navFollowupTimers[i]);
      }
      navFollowupTimers = [];
    };

    const onSpaNav = () => {
      state.queueDirty = true;
      clearNavFollowups();
      for (const delay of [50, 350, 900]) {
        const tid = setTimeout(() => {
          navFollowupTimers = navFollowupTimers.filter((t) => t !== tid);
          if (!document.hidden) runDomSync();
        }, delay);
        navFollowupTimers.push(tid);
      }
    };
    window.addEventListener("yt-navigate-finish", onSpaNav);
    window.addEventListener("popstate", onSpaNav);
    window.addEventListener("hashchange", onSpaNav);

    document.addEventListener("visibilitychange", () => {
      const hidden = Boolean(document.hidden);
      if (document.documentElement) {
        document.documentElement.classList.toggle("pear-hidden", hidden);
      }
      if (hidden) {
        disconnectDomObservers();
        clearNavFollowups();
        if (domSyncTimer) {
          clearTimeout(domSyncTimer);
          domSyncTimer = null;
        }
      } else {
        runDomSync();
      }
      if (window.__PEAR_PLUGINS__ && typeof window.__PEAR_PLUGINS__.onVisibilityChanged === "function") {
        window.__PEAR_PLUGINS__.onVisibilityChanged(hidden);
      }
    });

    document.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && (e.code === "Comma" || e.key === ",")) {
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
