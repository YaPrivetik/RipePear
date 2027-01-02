// RipePear - Renderer Plugins (Trusted-Types-Safe, Lazy AudioContext)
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
    normAnalyserNode: null,
    limiterNode: null,
    analyserNode: null,
    connectedVideo: null,
    audioGraphKey: "",
    lastSinkId: "",
    sbSegments: [],
    sbVideoId: "",
    sbQuerySig: "",
    videoToggleReducedQuality: false,
    qualityForced: false,
    currentVideoId: "",
    dislikedSkippedId: "",
    lastSkippedKey: "",
    skippedUndoKeys: new Set(),
    lyricsData: null,
    lyricsLoading: false,
    lyricsError: "",
    lyricsPanelOpen: false,
    lyricsUserToggled: false,
    activeLyricIdx: -1,
    clockTimer: null,
    vizRaf: 0,
    vizPeakHold: 0,
    coldStartPaused: false,
    crossfadeTimer: null,
    fadingOutActive: false,
    pendingFadeIn: false,
    fadeOutFloorVol: null,
    lastCrossfadeVol: -1,
    lastCrossfadeSetAt: 0,
    knownUserVolume: null,
    silenceSinceMs: 0,
    silenceSkipping: false,
    silenceBuf: null,
    userTargetVolume: null,
    cachedAccent: "#4cc764",
    colorSeq: 0,
    lastNavSig: "",
    lastPillsSig: "",
    pipModeActive: false,
    pillsResizeBound: false,
    pillsAdaptRaf: 0,
    reattachTimers: [],
    navResizeObserver: null,
    navObservedEls: null,
    navResizeBound: false,
    navAdaptRaf: 0,
    wheelBar: null,
    wheelHandler: null,
    lyricsDragMove: null,
    lyricsDragUp: null,
    activeDownloads: {},
  };

  function sendIpc(payload) {
    if (typeof __pearInternalPostIpc === "function") {
      __pearInternalPostIpc(payload);
    }
  }

  function isRu() {
    const st = runtime.ctrl && runtime.ctrl.getState ? runtime.ctrl.getState() : null;
    const lang = st && st.bootstrap && st.bootstrap.lang;
    return lang === "ru";
  }

  function L(ru, en) {
    return isRu() ? ru : en;
  }

  const SVG_NS = "http://www.w3.org/2000/svg";
  function makeSvg(paths, className, viewBox) {
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", viewBox || "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.9");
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

  function makePipSvg(active) {
    const svg = document.createElementNS(SVG_NS, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.8");
    svg.setAttribute("stroke-linecap", "round");
    svg.setAttribute("stroke-linejoin", "round");
    svg.setAttribute("aria-hidden", "true");
    svg.setAttribute("class", "pear-pill-ico pear-pill-ico--pip");
    const outer = document.createElementNS(SVG_NS, "rect");
    outer.setAttribute("x", "3");
    outer.setAttribute("y", "5");
    outer.setAttribute("width", "18");
    outer.setAttribute("height", "14");
    outer.setAttribute("rx", "2");
    svg.appendChild(outer);
    const inner = document.createElementNS(SVG_NS, "rect");
    inner.setAttribute("class", "pip-inner");
    inner.setAttribute("x", active ? "11" : "12");
    inner.setAttribute("y", active ? "11" : "12");
    inner.setAttribute("width", "7");
    inner.setAttribute("height", "5");
    inner.setAttribute("rx", "1");
    if (active) inner.setAttribute("fill", "currentColor");
    svg.appendChild(inner);
    return svg;
  }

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
      if (runtime.audioCtx && typeof runtime.normGainNode.gain.cancelScheduledValues === "function") {
        runtime.normGainNode.gain.cancelScheduledValues(runtime.audioCtx.currentTime);
      }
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
    if (runtime.normAnalyserNode) {
      try { runtime.normAnalyserNode.disconnect(); } catch (_) {}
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
        if (runtime.audioCtx.state === "suspended" && !video.paused) {
          ensureAudioContextRunning();
        }
      }
      runtime.audioGraphKey = "";
      resetAudioProcessingNodes();
      return;
    }
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return;

    try {
      if (!runtime.audioCtx) {
        runtime.audioCtx = new AudioCtx();
        runtime.audioDesiredRunning = !video.paused;
        if (video.paused && runtime.audioCtx.state === "running") {
          suspendAudioContextSafe();
        }
        if (isEnabled("custom-output-device") && typeof runtime.audioCtx.setSinkId === "function") {
          const sinkId = String(pCfg("custom-output-device").sinkId || "");
          runtime.audioCtx.setSinkId(sinkId).catch(() => {});
        }
      }
      if (!video.paused) {
        ensureAudioContextRunning();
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
      if (!runtime.normAnalyserNode) {
        runtime.normAnalyserNode = runtime.audioCtx.createAnalyser();
        runtime.normAnalyserNode.fftSize = 256;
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

      const eqOn = isEnabled("equalizer");
      const compOn = isEnabled("audio-compressor");
      const normOn = isEnabled("loudness-normalization");
      const vizOrSilenceOn = isEnabled("visualizer") || isEnabled("skip-silences");
      const graphKey = `${eqOn ? 1 : 0}|${compOn ? 1 : 0}|${normOn ? 1 : 0}|${vizOrSilenceOn ? 1 : 0}`;

      if (runtime.connectedVideo !== video || runtime.audioGraphKey !== graphKey) {
        disconnectAudioNodes();
        runtime.sourceNode = source;
        runtime.connectedVideo = video;
        runtime.audioGraphKey = graphKey;

        let prev = source;
        if (eqOn) {
          prev.connect(runtime.preampNode);
          prev = runtime.preampNode;
          for (const f of runtime.eqFilters) {
            prev.connect(f);
            prev = f;
          }
        }
        if (compOn) {
          prev.connect(runtime.compressorNode);
          prev = runtime.compressorNode;
        }
        if (normOn) {
          // Pre-gain side-branch tap prevents feedback loops inside loudness normalization.
          prev.connect(runtime.normAnalyserNode);
          prev.connect(runtime.normGainNode);
          prev = runtime.normGainNode;
          prev.connect(runtime.limiterNode);
          prev = runtime.limiterNode;
        } else if (runtime.normGainNode) {
          if (runtime.audioCtx && typeof runtime.normGainNode.gain.cancelScheduledValues === "function") {
            runtime.normGainNode.gain.cancelScheduledValues(runtime.audioCtx.currentTime);
          }
          runtime.normGainNode.gain.value = 1;
        }
        if (vizOrSilenceOn) {
          prev.connect(runtime.analyserNode);
          prev = runtime.analyserNode;
        }
        prev.connect(runtime.audioCtx.destination);
      } else if (!normOn && runtime.normGainNode) {
        if (runtime.audioCtx && typeof runtime.normGainNode.gain.cancelScheduledValues === "function") {
          runtime.normGainNode.gain.cancelScheduledValues(runtime.audioCtx.currentTime);
        }
        runtime.normGainNode.gain.value = 1;
      }

      // Apply Equalizer gains & preamp in-place
      const eq = pCfg("equalizer");
      const bands = Array.isArray(eq.bands) ? eq.bands : [];
      const rawPreamp = Number(eq.preampDb);
      const preampDb = Number.isFinite(rawPreamp) ? Math.max(-12, Math.min(12, rawPreamp)) : 0;
      if (runtime.preampNode) {
        runtime.preampNode.gain.value = eqOn ? Math.pow(10, preampDb / 20) : 1;
      }
      runtime.eqFilters.forEach((filter, i) => {
        const rawBand = Number(bands[i]);
        const clamped = Number.isFinite(rawBand) ? Math.max(-12, Math.min(12, rawBand)) : 0;
        filter.gain.value = eqOn ? clamped : 0;
      });

      // Apply Audio Compressor in-place
      if (runtime.compressorNode) {
        if (compOn) {
          const ac = pCfg("audio-compressor");
          const threshold = Number.isFinite(Number(ac.threshold)) ? Number(ac.threshold) : -24;
          const ratio = Number.isFinite(Number(ac.ratio)) ? Number(ac.ratio) : 6;
          runtime.compressorNode.threshold.value = Math.max(-60, Math.min(0, threshold));
          runtime.compressorNode.ratio.value = Math.max(1, Math.min(20, ratio));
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
      runtime.colorSeq += 1;
      root.style.removeProperty("--pear-album-accent");
      root.style.removeProperty("--pear-album-glow");
      runtime.cachedAccent = "#4cc764";
    }
  }

  function formatClockEl(el) {
    if (!el) return;
    const now = new Date();
    const nextText = now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    el.title = now.toLocaleDateString(isRu() ? "ru-RU" : undefined, {
      weekday: "long",
      day: "numeric",
      month: "long",
    });
    if (el.textContent && el.textContent !== nextText) {
      el.classList.add("pear-tick");
      setTimeout(() => {
        el.textContent = nextText;
        el.classList.remove("pear-tick");
      }, 120);
    } else {
      el.textContent = nextText;
    }
  }

  function syncClockTimer() {
    if (isEnabled("clock") && !document.hidden) {
      formatClockEl(document.getElementById("pear-clock-display"));
      if (!runtime.clockTimer) {
        runtime.clockTimer = setInterval(() => {
          if (document.hidden) return;
          formatClockEl(document.getElementById("pear-clock-display"));
        }, 15000);
      }
    } else if (runtime.clockTimer) {
      clearInterval(runtime.clockTimer);
      runtime.clockTimer = null;
    }
  }

  function rectsOverlap(a, b, gap) {
    const g = gap || 0;
    return !(
      a.right + g <= b.left ||
      a.left - g >= b.right ||
      a.bottom <= b.top ||
      a.top >= b.bottom
    );
  }

  function updateNavbarAdaptivity() {
    const container = document.getElementById("pear-nav-controls");
    if (!container) return;
    if (container.classList.contains("pear-floating-trigger")) {
      container.classList.toggle("pear-nav--compact", window.innerWidth < 760);
      container.classList.toggle("pear-nav--minimal", window.innerWidth < 480);
      return;
    }
    const navBar = document.querySelector("ytmusic-nav-bar");
    const searchEl = document.querySelector("ytmusic-search-box, ytmusic-nav-bar .center-content");
    const searchOpened = Boolean(
      searchEl && (searchEl.hasAttribute("opened") || searchEl.hasAttribute("has-query"))
    );
    const navW = navBar ? navBar.getBoundingClientRect().width : window.innerWidth;

    // Reset to measure natural full width first
    container.classList.remove("pear-nav--compact", "pear-nav--minimal");

    let compact = navW < 1040 || searchOpened;
    if (!compact && searchEl) {
      const cRect = container.getBoundingClientRect();
      const sRect = searchEl.getBoundingClientRect();
      if (sRect.width > 0 && cRect.width > 0 && rectsOverlap(cRect, sRect, 18)) {
        compact = true;
      }
    }
    if (compact) container.classList.add("pear-nav--compact");

    let minimal = navW < 680;
    if (!minimal && searchEl) {
      const cRect = container.getBoundingClientRect();
      const sRect = searchEl.getBoundingClientRect();
      if (sRect.width > 0 && cRect.width > 0 && rectsOverlap(cRect, sRect, 8)) {
        minimal = true;
      }
    }
    if (minimal) container.classList.add("pear-nav--minimal");
  }

  function scheduleNavbarAdaptivity() {
    if (runtime.navAdaptRaf) return;
    runtime.navAdaptRaf = requestAnimationFrame(() => {
      runtime.navAdaptRaf = 0;
      updateNavbarAdaptivity();
    });
  }

  function ensureNavbarObservers() {
    if (!runtime.navResizeBound) {
      runtime.navResizeBound = true;
      window.addEventListener("resize", scheduleNavbarAdaptivity, { passive: true });
    }
    if (document.hidden) {
      if (runtime.navResizeObserver) {
        runtime.navResizeObserver.disconnect();
        runtime.navResizeObserver = null;
        runtime.navObservedEls = null;
      }
      return false;
    }
    if (typeof ResizeObserver === "function") {
      const navBar = document.querySelector("ytmusic-nav-bar");
      const searchBox = document.querySelector("ytmusic-search-box");
      const prev = runtime.navObservedEls;
      if (runtime.navResizeObserver && prev && prev.navBar === navBar && prev.searchBox === searchBox) {
        return false;
      }
      if (runtime.navResizeObserver) runtime.navResizeObserver.disconnect();
      const ro = new ResizeObserver(scheduleNavbarAdaptivity);
      if (navBar) ro.observe(navBar);
      if (searchBox) ro.observe(searchBox);
      runtime.navResizeObserver = ro;
      runtime.navObservedEls = { navBar, searchBox };
      return true;
    }
    return false;
  }

  function ensureNavbarControls() {
    if (!document.body) return;
    if (!isEnabled("navigation") && !isEnabled("in-app-menu") && !isEnabled("clock")) {
      const old = document.getElementById("pear-nav-controls");
      if (old) old.remove();
      if (runtime.navResizeObserver) {
        runtime.navResizeObserver.disconnect();
        runtime.navResizeObserver = null;
        runtime.navObservedEls = null;
      }
      runtime.lastNavSig = "";
      syncClockTimer();
      return;
    }
    const posMode = String(pCfg("in-app-menu").position || "auto");
    const rightContent = document.querySelector("ytmusic-nav-bar .right-content");
    const leftContent = document.querySelector("ytmusic-nav-bar .left-content");
    const navBarFallback = document.querySelector("ytmusic-nav-bar");

    let anchor = null;
    let modeClass = "pear-floating-trigger";
    if (posMode === "floating") {
      anchor = null;
      modeClass = "pear-floating-trigger";
    } else if (posMode === "left" && leftContent) {
      anchor = leftContent;
      modeClass = "pear-nav-pos-left";
    } else if (rightContent) {
      anchor = rightContent;
      modeClass = "pear-nav-pos-right";
    } else if (navBarFallback) {
      anchor = navBarFallback;
      modeClass = "pear-nav-pos-right";
    }

    let container = document.getElementById("pear-nav-controls");
    const langCode = isRu() ? "ru" : "en";
    const sig = `${isEnabled("navigation")}|${isEnabled("in-app-menu")}|${isEnabled("clock")}|${posMode}|${modeClass}|${Boolean(anchor)}|${langCode}`;

    const attachToAnchor = (elNode) => {
      elNode.classList.remove("pear-floating-trigger", "pear-nav-pos-right", "pear-nav-pos-left");
      elNode.classList.add(modeClass);
      if (!anchor) {
        if (elNode.parentElement !== document.body) document.body.appendChild(elNode);
      } else if (posMode === "left") {
        if (elNode.parentElement !== anchor) anchor.appendChild(elNode);
      } else if (elNode.parentElement !== anchor || anchor.firstElementChild !== elNode) {
        anchor.prepend(elNode);
      }
    };

    if (container && runtime.lastNavSig === sig) {
      attachToAnchor(container);
      if (ensureNavbarObservers()) scheduleNavbarAdaptivity();
      syncClockTimer();
      return;
    }
    runtime.lastNavSig = sig;

    if (!container) {
      container = document.createElement("div");
      container.id = "pear-nav-controls";
      container.className = "pear-nav-controls";
    }
    attachToAnchor(container);

    // Rebuild safely using DOM node removal (Trusted Types compliant)
    while (container.firstChild) container.removeChild(container.firstChild);

    if (isEnabled("navigation")) {
      const backBtn = document.createElement("button");
      backBtn.type = "button";
      backBtn.className = "pear-nav-btn pear-nav-btn--back";
      backBtn.title = L("Назад", "Back");
      backBtn.setAttribute("aria-label", L("Назад", "Back"));
      backBtn.appendChild(makeSvg(["M15 18l-6-6 6-6"], "pear-nav-btn-icon"));
      backBtn.addEventListener("click", () => history.back());

      const fwdBtn = document.createElement("button");
      fwdBtn.type = "button";
      fwdBtn.className = "pear-nav-btn pear-nav-btn--fwd";
      fwdBtn.title = L("Вперёд", "Forward");
      fwdBtn.setAttribute("aria-label", L("Вперёд", "Forward"));
      fwdBtn.appendChild(makeSvg(["M9 18l6-6-6-6"], "pear-nav-btn-icon"));
      fwdBtn.addEventListener("click", () => history.forward());

      container.appendChild(backBtn);
      container.appendChild(fwdBtn);
    }

    if (isEnabled("in-app-menu")) {
      const pearBtn = document.createElement("button");
      pearBtn.type = "button";
      pearBtn.id = "pear-open-settings-btn";
      pearBtn.className = "pear-nav-btn pear-nav-btn--pear";
      const settingsLabel = L("Настройки", "Settings");
      pearBtn.title = L("Настройки RipePear (Ctrl+,)", "RipePear Settings (Ctrl+,)");
      pearBtn.setAttribute("aria-label", settingsLabel);
      const sNode = (tag, attrs) => {
        const n = document.createElementNS(SVG_NS, tag);
        for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, String(v));
        return n;
      };
      const ico = sNode("svg", { viewBox: "0 0 256 256", width: 16, height: 16, "aria-hidden": "true" });
      ico.setAttribute("class", "pear-nav-logo");
      const defs = sNode("defs", {});
      const gBg = sNode("linearGradient", { id: "pear-nav-bg", x1: "0", y1: "0", x2: "1", y2: "1" });
      gBg.appendChild(sNode("stop", { offset: "0%", "stop-color": "#171B19" }));
      gBg.appendChild(sNode("stop", { offset: "100%", "stop-color": "#0D100F" }));
      const gPear = sNode("linearGradient", { id: "pear-nav-pear", x1: "0", y1: "0", x2: "0", y2: "1" });
      gPear.appendChild(sNode("stop", { offset: "0%", "stop-color": "#D8F553" }));
      gPear.appendChild(sNode("stop", { offset: "100%", "stop-color": "#86D93B" }));
      defs.appendChild(gBg);
      defs.appendChild(gPear);
      ico.appendChild(defs);
      ico.appendChild(sNode("rect", { x: 12, y: 12, width: 232, height: 232, rx: 58, ry: 58, fill: "url(#pear-nav-bg)" }));
      ico.appendChild(sNode("path", { d: "M128 66 C147 66 159 80 160 100 C161 117 185 132 185 159 C185 191 160 216 128 216 C96 216 71 191 71 159 C71 132 95 117 96 100 C97 80 109 66 128 66 Z", fill: "url(#pear-nav-pear)" }));
      ico.appendChild(sNode("path", { d: "M133 57 C134 37 150 25 170 28 C168 48 152 60 133 57 Z", fill: "#4ADE80" }));
      ico.appendChild(sNode("path", { d: "M111 141.5 C111 136.6 116.4 133.6 120.6 136.1 L153.2 154.6 C157.4 157.0 157.4 163.0 153.2 165.4 L120.6 183.9 C116.4 186.4 111 183.4 111 178.5 Z", fill: "#111413" }));
      pearBtn.appendChild(ico);
      const lbl = document.createElement("span");
      lbl.className = "pear-nav-btn-label";
      lbl.textContent = settingsLabel;
      pearBtn.appendChild(lbl);
      pearBtn.addEventListener("click", () => {
        if (runtime.ctrl) runtime.ctrl.openSettings();
      });
      container.appendChild(pearBtn);
    }

    if (isEnabled("clock")) {
      const clockSpan = document.createElement("span");
      clockSpan.id = "pear-clock-display";
      clockSpan.className = "pear-clock";
      formatClockEl(clockSpan);
      container.appendChild(clockSpan);
    }
    syncClockTimer();
    ensureNavbarObservers();
    scheduleNavbarAdaptivity();
  }

  function formatShortTime(secs) {
    const s = Math.max(0, Math.floor(Number(secs) || 0));
    const m = Math.floor(s / 60);
    const r = s % 60;
    return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
  }

  function ensureAudioContextRunning() {
    runtime.audioDesiredRunning = true;
    if (!runtime.audioCtx) return;
    if (runtime.audioCtx.state === "suspended" || runtime.audioSuspendInFlight) {
      runtime.audioCtx.resume().catch(() => {});
    }
  }

  function suspendAudioContextSafe() {
    runtime.audioDesiredRunning = false;
    if (!runtime.audioCtx || runtime.audioCtx.state !== "running") return;
    runtime.audioSuspendInFlight = true;
    runtime.audioCtx.suspend()
      .then(() => {
        runtime.audioSuspendInFlight = false;
        if (runtime.audioDesiredRunning && runtime.audioCtx && runtime.audioCtx.state === "suspended") {
          runtime.audioCtx.resume().catch(() => {});
        }
      })
      .catch(() => {
        runtime.audioSuspendInFlight = false;
      });
  }

  function parseFadeMs(raw, fallbackMs) {
    if (raw === null || raw === undefined || raw === "" || typeof raw === "boolean") {
      return fallbackMs;
    }
    const n = Number(raw);
    return Number.isFinite(n) ? n : fallbackMs;
  }

  function markInternalVolumeWrite(linear, curved) {
    const ctrl = runtime.ctrl || window.__PEAR_CONTROL__;
    if (ctrl && typeof ctrl.markInternalVolume === "function") {
      ctrl.markInternalVolume(linear, curved);
      return;
    }
    window.__PEAR_LAST_LINEAR_VOL__ = linear;
    window.__PEAR_LAST_CURVED_VOL__ = curved;
    window.__PEAR_INTERNAL_VOLUME__ = true;
  }

  function setCrossfadeVolume(video, vol) {
    if (!video) return;
    const rawNum = Number(vol);
    if (!Number.isFinite(rawNum)) return;
    const clamped = Math.max(0, Math.min(1, rawNum));
    runtime.lastCrossfadeVol = clamped;
    runtime.lastCrossfadeSetAt = performance.now();
    window.__PEAR_CROSSFADE_ACTIVE__ = true;
    window.__PEAR_INTERNAL_FADE__ = true;
    const linear = typeof window.__PEAR_PLUGINS__ !== "undefined"
      && window.__PEAR_PLUGINS__
      && typeof window.__PEAR_PLUGINS__.invertVolumeCurve === "function"
      ? window.__PEAR_PLUGINS__.invertVolumeCurve(clamped)
      : clamped;
    markInternalVolumeWrite(linear, clamped);
    try {
      video.volume = clamped;
    } finally {
      setTimeout(() => {
        if (!runtime.crossfadeTimer && !runtime.fadingOutActive) {
          window.__PEAR_CROSSFADE_ACTIVE__ = false;
          if (!window.__PEAR_SLEEP_FADE_ACTIVE__) {
            window.__PEAR_INTERNAL_FADE__ = false;
          }
        }
      }, 60);
    }
  }

  function resolveCrossfadeTargetVol(video) {
    if (runtime.userTargetVolume !== null && runtime.userTargetVolume > 0.01) {
      return runtime.userTargetVolume;
    }
    if (runtime.knownUserVolume !== null && runtime.knownUserVolume > 0.01) {
      return runtime.knownUserVolume;
    }
    if (video && video.volume > 0.05) {
      return video.volume;
    }
    return 0.8;
  }

  function startCrossfadeFadeIn(video) {
    if (!video) return;
    if (runtime.crossfadeTimer) {
      clearInterval(runtime.crossfadeTimer);
      runtime.crossfadeTimer = null;
    }
    runtime.fadingOutActive = false;
    runtime.fadeOutFloorVol = null;
    runtime.pendingFadeIn = false;

    const fadeInMs = Math.max(0, Math.min(8000, parseFadeMs(pCfg("crossfade").fadeInMs, 1500)));
    const targetVol = resolveCrossfadeTargetVol(video);
    if (fadeInMs <= 0) {
      setCrossfadeVolume(video, targetVol);
      runtime.knownUserVolume = targetVol;
      runtime.userTargetVolume = null;
      return;
    }
    runtime.userTargetVolume = targetVol;
    const tickMs = 50;
    const steps = Math.max(1, Math.round(fadeInMs / tickMs));
    const startVol = Math.min(0.03, targetVol);
    let stepIdx = 0;
    setCrossfadeVolume(video, startVol);
    runtime.crossfadeTimer = setInterval(() => {
      if (!isEnabled("crossfade") || !video.isConnected) {
        clearInterval(runtime.crossfadeTimer);
        runtime.crossfadeTimer = null;
        if (video.isConnected && runtime.userTargetVolume !== null) {
          setCrossfadeVolume(video, runtime.userTargetVolume);
        }
        runtime.userTargetVolume = null;
        return;
      }
      stepIdx += 1;
      if (stepIdx >= steps) {
        setCrossfadeVolume(video, targetVol);
        runtime.knownUserVolume = targetVol;
        runtime.userTargetVolume = null;
        clearInterval(runtime.crossfadeTimer);
        runtime.crossfadeTimer = null;
      } else {
        const nextVol = startVol + ((targetVol - startVol) * stepIdx) / steps;
        setCrossfadeVolume(video, nextVol);
      }
    }, tickMs);
  }

  function isElementVisible(node) {
    if (!node || !node.isConnected) return false;
    if (node.hidden) return false;
    const cs = getComputedStyle(node);
    return cs.display !== "none" && cs.visibility !== "hidden";
  }

  function updatePlayerBarPillsAdaptivity() {
    const wrap = document.getElementById("pear-player-pills");
    if (!wrap) return;
    const btnCount = wrap.querySelectorAll(".pear-pill-btn").length;
    const compact = btnCount >= 4 || window.innerWidth < 1280;
    wrap.classList.toggle("pear-pills--compact", compact);
  }

  function schedulePillsAdaptivity() {
    if (runtime.pillsAdaptRaf) return;
    runtime.pillsAdaptRaf = requestAnimationFrame(() => {
      runtime.pillsAdaptRaf = 0;
      ensurePlayerBarPills();
    });
  }

  function scheduleCompactExitReattach() {
    if (Array.isArray(runtime.reattachTimers)) {
      for (const tid of runtime.reattachTimers) clearTimeout(tid);
    }
    runtime.reattachTimers = [];
    runtime.lastPillsSig = "";
    runtime.lastNavSig = "";
    ensureNavbarControls();
    ensurePlayerBarPills();
    for (const delayMs of [120, 350, 750]) {
      const tid = setTimeout(() => {
        const wrap = document.getElementById("pear-player-pills");
        if (!wrap || !wrap.isConnected || !isElementVisible(wrap.parentElement) || wrap.children.length === 0) {
          runtime.lastPillsSig = "";
        }
        const nav = document.getElementById("pear-nav-controls");
        if (!nav || !nav.isConnected || !isElementVisible(nav.parentElement)) {
          runtime.lastNavSig = "";
        }
        ensureNavbarControls();
        ensurePlayerBarPills();
        updatePlayerBarPillsAdaptivity();
      }, delayMs);
      runtime.reattachTimers.push(tid);
    }
  }

  function renderPipOverlay() {
    if (!document.body) return;
    let root = document.getElementById("pear-pip-overlay");
    if (!runtime.pipModeActive) {
      if (root) root.remove();
      if (document.documentElement) {
        document.documentElement.classList.remove("pear-pip-has-video");
      }
      return;
    }

    const v = document.querySelector("video");
    const vtHidden = isEnabled("video-toggle") && Boolean(pCfg("video-toggle").hideVideo);
    const hasVideo = Boolean(v && v.videoWidth > 0 && v.videoHeight > 0 && !vtHidden);
    if (document.documentElement) {
      document.documentElement.classList.toggle("pear-pip-has-video", hasVideo);
    }

    const ctrl = runtime.ctrl;
    if (!root) {
      root = document.createElement("div");
      root.id = "pear-pip-overlay";
      root.className = "pear-pip-overlay";
      root.addEventListener("mousedown", (e) => {
        if (e.button !== 0) return;
        if (e.target && e.target.closest && e.target.closest("button, input, a, select, .pear-resize-handle")) return;
        e.preventDefault();
        sendIpc({ type: "dragWindow" });
      });

      for (const dir of ["n", "s", "e", "w", "ne", "nw", "se", "sw"]) {
        const handle = document.createElement("div");
        handle.className = `pear-resize-handle pear-resize-${dir}`;
        handle.setAttribute("data-resize", dir);
        handle.setAttribute("aria-hidden", "true");
        handle.addEventListener("mousedown", (e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          e.stopPropagation();
          sendIpc({ type: "dragResizeWindow", direction: dir });
        });
        root.appendChild(handle);
      }

      const bg = document.createElement("div");
      bg.id = "pear-pip-art-wrap";
      bg.className = "pear-pip-art-wrap";
      const art = document.createElement("img");
      art.id = "pear-pip-art";
      art.className = "pear-pip-art";
      art.alt = L("Обложка альбома", "Album art");
      art.onerror = () => { art.style.opacity = "0"; };
      art.onload = () => { art.style.opacity = "1"; };
      bg.appendChild(art);
      root.appendChild(bg);

      const topBar = document.createElement("div");
      topBar.className = "pear-pip-top";
      const exitBtn = document.createElement("button");
      exitBtn.type = "button";
      exitBtn.className = "pear-pip-btn pear-pip-exit";
      exitBtn.title = L("Выйти из PiP (Esc)", "Exit PiP (Esc)");
      exitBtn.setAttribute("aria-label", exitBtn.title);
      exitBtn.appendChild(makeSvg(["M18 6L6 18", "M6 6l12 12"], "pear-pill-ico"));
      exitBtn.addEventListener("click", () => {
        sendIpc({ type: "setPipMode", enabled: false });
      });
      topBar.appendChild(exitBtn);
      root.appendChild(topBar);

      const bottom = document.createElement("div");
      bottom.className = "pear-pip-bottom";

      const meta = document.createElement("div");
      meta.className = "pear-pip-meta";
      const titleEl = document.createElement("div");
      titleEl.id = "pear-pip-title";
      titleEl.className = "pear-pip-title";
      titleEl.textContent = L("Ничего не играет", "Nothing playing");
      const artistEl = document.createElement("div");
      artistEl.id = "pear-pip-artist";
      artistEl.className = "pear-pip-artist";
      artistEl.textContent = "YouTube Music";
      meta.appendChild(titleEl);
      meta.appendChild(artistEl);

      const controls = document.createElement("div");
      controls.className = "pear-pip-controls";
      const prevBtn = document.createElement("button");
      prevBtn.type = "button";
      prevBtn.className = "pear-pip-btn";
      prevBtn.setAttribute("aria-label", L("Предыдущий трек", "Previous track"));
      prevBtn.appendChild(makeSvg(["M19 20L9 12l10-8v16z", "M5 19V5"], "pear-pill-ico"));
      prevBtn.addEventListener("click", () => ctrl && ctrl.previous());

      const playBtn = document.createElement("button");
      playBtn.id = "pear-pip-play";
      playBtn.type = "button";
      playBtn.className = "pear-pip-btn pear-pip-btn--primary";
      playBtn.setAttribute("aria-label", L("Пауза или воспроизведение", "Play or Pause"));
      playBtn.appendChild(makeSvg(["M6 4l14 8-14 8V4z"], "pear-pill-ico"));
      playBtn.addEventListener("click", () => ctrl && ctrl.togglePlay());

      const nextBtn = document.createElement("button");
      nextBtn.type = "button";
      nextBtn.className = "pear-pip-btn";
      nextBtn.setAttribute("aria-label", L("Следующий трек", "Next track"));
      nextBtn.appendChild(makeSvg(["M5 4l10 8-10 8V4z", "M19 5v14"], "pear-pill-ico"));
      nextBtn.addEventListener("click", () => ctrl && ctrl.next());

      controls.appendChild(prevBtn);
      controls.appendChild(playBtn);
      controls.appendChild(nextBtn);

      const row = document.createElement("div");
      row.className = "pear-pip-row";
      row.appendChild(meta);
      row.appendChild(controls);

      const seekRow = document.createElement("div");
      seekRow.className = "pear-pip-seek-row";
      const curEl = document.createElement("span");
      curEl.id = "pear-pip-cur";
      curEl.className = "pear-pip-time";
      curEl.textContent = "00:00";
      const seek = document.createElement("input");
      seek.id = "pear-pip-seek";
      seek.className = "pear-pip-seek";
      seek.type = "range";
      seek.min = "0";
      seek.max = "100";
      seek.value = "0";
      seek.setAttribute("aria-label", L("Позиция трека", "Track position"));
      const markSeekDrag = (dragging) => {
        seek.dataset.dragging = dragging ? "1" : "";
      };
      const endSeekDrag = () => markSeekDrag(false);
      seek.addEventListener("pointerdown", (e) => {
        markSeekDrag(true);
        try { seek.setPointerCapture(e.pointerId); } catch (_) {}
      });
      seek.addEventListener("pointerup", endSeekDrag);
      seek.addEventListener("pointercancel", endSeekDrag);
      seek.addEventListener("lostpointercapture", endSeekDrag);
      seek.addEventListener("input", () => {
        const curV = document.querySelector("video");
        if (curV && Number.isFinite(curV.duration) && curV.duration > 0) {
          curV.currentTime = (Number(seek.value) / 100) * curV.duration;
        }
      });
      const durEl = document.createElement("span");
      durEl.id = "pear-pip-dur";
      durEl.className = "pear-pip-time";
      durEl.textContent = "00:00";
      seekRow.appendChild(curEl);
      seekRow.appendChild(seek);
      seekRow.appendChild(durEl);

      bottom.appendChild(row);
      bottom.appendChild(seekRow);
      root.appendChild(bottom);
      document.body.appendChild(root);
    }

    const st = ctrl && ctrl.getState ? ctrl.getState() : null;
    const song = st && st.currentSong;
    const art = document.getElementById("pear-pip-art");
    const titleEl = document.getElementById("pear-pip-title");
    const artistEl = document.getElementById("pear-pip-artist");
    if (song) {
      if (art) {
        if (song.imageSrc) {
          if (art.getAttribute("src") !== song.imageSrc) {
            art.style.opacity = "1";
            art.src = song.imageSrc;
          }
        } else {
          art.removeAttribute("src");
          art.style.opacity = "0";
        }
      }
      if (titleEl) titleEl.textContent = song.title || L("Неизвестный трек", "Unknown Track");
      if (artistEl) artistEl.textContent = song.artist || "YouTube Music";
    }
    const playBtn = document.getElementById("pear-pip-play");
    if (v && playBtn) {
      const nextMode = v.paused ? "play" : "pause";
      if (playBtn.getAttribute("data-state") !== nextMode) {
        playBtn.setAttribute("data-state", nextMode);
        while (playBtn.firstChild) playBtn.removeChild(playBtn.firstChild);
        playBtn.appendChild(
          v.paused
            ? makeSvg(["M6 4l14 8-14 8V4z"], "pear-pill-ico pear-ico-pop")
            : makeSvg(["M6 4h4v16H6z", "M14 4h4v16h-4z"], "pear-pill-ico pear-ico-pop")
        );
      }
    }
    const seek = document.getElementById("pear-pip-seek");
    const curEl = document.getElementById("pear-pip-cur");
    const durEl = document.getElementById("pear-pip-dur");
    if (v && seek && seek.dataset.dragging !== "1" && Number.isFinite(v.duration) && v.duration > 0) {
      seek.value = String(Math.round(((v.currentTime || 0) / v.duration) * 100));
      if (curEl) curEl.textContent = formatShortTime(v.currentTime || 0);
      if (durEl) durEl.textContent = formatShortTime(v.duration);
    }
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && runtime.pipModeActive) {
      sendIpc({ type: "setPipMode", enabled: false });
    }
  });

  function ensurePlayerBarPills() {
    const rightControlsHost = document.querySelector("ytmusic-player-bar #right-controls, ytmusic-player-bar .right-controls");
    const volumeSlider = rightControlsHost
      ? rightControlsHost.querySelector("#volume-slider, .volume-slider")
      : null;
    const rightControls = document.querySelector("ytmusic-player-bar .right-controls-buttons");
    const volumeParent = (volumeSlider && volumeSlider.parentElement && isElementVisible(volumeSlider.parentElement))
      ? volumeSlider.parentElement
      : null;

    let anchorMode = "";
    let targetParent = null;
    if (volumeParent) {
      anchorMode = "before-vol";
      targetParent = volumeParent;
    } else if (rightControls && isElementVisible(rightControls)) {
      anchorMode = "buttons";
      targetParent = rightControls;
    } else if (rightControlsHost && isElementVisible(rightControlsHost)) {
      anchorMode = "host";
      targetParent = rightControlsHost;
    } else if (rightControls || rightControlsHost) {
      anchorMode = "fallback";
      targetParent = rightControls || rightControlsHost;
    } else {
      return;
    }

    if (!runtime.pillsResizeBound) {
      runtime.pillsResizeBound = true;
      window.addEventListener("resize", schedulePillsAdaptivity, { passive: true });
    }

    const rate = isEnabled("playback-speed") ? Number(pCfg("playback-speed").playbackSpeed || 1.0) : 1.0;
    const varispeedSig = isEnabled("playback-speed") && Boolean(pCfg("playback-speed").varispeed) ? 1 : 0;
    const pipOn = isEnabled("picture-in-picture");
    const dlCfg = pCfg("downloader");
    const dlFmt = String(dlCfg.format || "mp3").toUpperCase();
    const curDl = runtime.currentVideoId ? runtime.activeDownloads[runtime.currentVideoId] : null;
    const dlSig = curDl ? `${curDl.status}:${Math.round(curDl.percent || 0)}` : dlFmt;
    const vtHide = isEnabled("video-toggle") && Boolean(pCfg("video-toggle").hideVideo);
    const extSig = window.__PEAR_PLUGINS_EXT__.map((ext) => (ext.pillSig ? ext.pillSig() : "")).join("|");
    const langCode = isRu() ? "ru" : "en";
    const pipActive = Boolean(document.pictureInPictureElement || runtime.pipModeActive);
    const sig = `${anchorMode}|${isEnabled("playback-speed")}:${rate}:${varispeedSig}|${pipOn}:${pipActive}|${isEnabled("synced-lyrics")}:${runtime.lyricsPanelOpen}|${isEnabled("downloader")}:${dlSig}|${isEnabled("video-toggle")}:${vtHide}|${extSig}|${langCode}`;
    let wrap = document.getElementById("pear-player-pills");
    const correctAnchor = Boolean(
      wrap &&
      wrap.isConnected &&
      isElementVisible(wrap.parentElement) &&
      (anchorMode === "before-vol"
        ? (wrap.parentElement === volumeParent && wrap.nextElementSibling === volumeSlider)
        : (wrap.parentElement === targetParent))
    );
    if (wrap && correctAnchor && runtime.lastPillsSig === sig) {
      updatePlayerBarPillsAdaptivity();
      return;
    }
    runtime.lastPillsSig = sig;
    if (!wrap) {
      wrap = document.createElement("div");
      wrap.id = "pear-player-pills";
      wrap.className = "pear-player-pills";
    }
    if (!wrap.__pearStopPropBound) {
      wrap.__pearStopPropBound = true;
      const stopBubble = (e) => e.stopPropagation();
      wrap.addEventListener("click", stopBubble);
      wrap.addEventListener("dblclick", stopBubble);
      wrap.addEventListener("mousedown", stopBubble);
      wrap.addEventListener("mouseup", stopBubble);
      wrap.addEventListener("pointerdown", stopBubble);
      wrap.addEventListener("pointerup", stopBubble);
    }
    if (anchorMode === "before-vol" && volumeParent && volumeSlider) {
      if (wrap.parentElement !== volumeParent || wrap.nextElementSibling !== volumeSlider) {
        volumeParent.insertBefore(wrap, volumeSlider);
      }
    } else if (wrap.parentElement !== targetParent) {
      targetParent.prepend(wrap);
    }
    while (wrap.firstChild) wrap.removeChild(wrap.firstChild);

    if (isEnabled("playback-speed")) {
      const cfg = pCfg("playback-speed");
      const rate = Number(cfg.playbackSpeed || 1.0);
      const speedBtn = document.createElement("button");
      speedBtn.type = "button";
      speedBtn.className = "pear-pill-btn";
      speedBtn.textContent = rate.toFixed(2).replace(/\.00$/, "") + "x";
      speedBtn.title = L("Переключить скорость воспроизведения", "Cycle playback speed");
      speedBtn.addEventListener("click", () => {
        const steps = [0.75, 1.0, 1.25, 1.5, 2.0];
        const idx = steps.findIndex((s) => Math.abs(s - rate) < 0.05);
        const next = steps[(idx + 1) % steps.length];
        const v = document.querySelector("video");
        if (v && !runtime.silenceSkipping) v.playbackRate = next;
        speedBtn.classList.remove("pear-ico-pop");
        void speedBtn.offsetWidth;
        speedBtn.classList.add("pear-ico-pop");
        sendIpc({
          type: "updatePluginConfig",
          plugin_id: "playback-speed",
          patch: { playbackSpeed: next },
        });
      });
      wrap.appendChild(speedBtn);
      const v = document.querySelector("video");
      if (v && !runtime.silenceSkipping && Math.abs(v.playbackRate - rate) > 0.01) v.playbackRate = rate;
    } else {
      const v = document.querySelector("video");
      if (v && !runtime.silenceSkipping && v.playbackRate !== 1.0) v.playbackRate = 1.0;
    }
    const vidEl = document.querySelector("video");
    if (vidEl) {
      const varispeed = isEnabled("playback-speed") && Boolean(pCfg("playback-speed").varispeed);
      vidEl.preservesPitch = !varispeed;
      vidEl.webkitPreservesPitch = !varispeed;
    }

    if (isEnabled("picture-in-picture")) {
      const pipBtn = document.createElement("button");
      pipBtn.type = "button";
      pipBtn.id = "pear-pip-pill";
      pipBtn.className = "pear-pill-btn" + (pipActive ? " is-active" : "");
      pipBtn.title = L("Картинка в картинке (PiP)", "Toggle Picture-in-Picture");
      pipBtn.setAttribute("aria-label", pipBtn.title);
      pipBtn.appendChild(makePipSvg(pipActive));
      const pipLbl = document.createElement("span");
      pipLbl.className = "pear-pill-lbl";
      pipLbl.textContent = "PiP";
      pipBtn.appendChild(pipLbl);
      pipBtn.addEventListener("click", async () => {
        if (document.pictureInPictureElement) {
          document.exitPictureInPicture().catch(() => {});
          return;
        }
        if (runtime.pipModeActive) {
          sendIpc({ type: "setPipMode", enabled: false });
          return;
        }
        const v = document.querySelector("video");
        if (
          v &&
          document.pictureInPictureEnabled &&
          typeof v.requestPictureInPicture === "function" &&
          v.videoWidth > 0 &&
          v.readyState >= 1
        ) {
          try {
            v.disablePictureInPicture = false;
            await v.requestPictureInPicture();
            return;
          } catch (_) {
            // Fall back to native frameless always-on-top PiP window on WebView2
          }
        }
        sendIpc({ type: "setPipMode", enabled: true });
      });
      wrap.appendChild(pipBtn);
    }

    if (isEnabled("synced-lyrics")) {
      const lyrBtn = document.createElement("button");
      lyrBtn.type = "button";
      lyrBtn.id = "pear-lyrics-pill";
      lyrBtn.className = "pear-pill-btn" + (runtime.lyricsPanelOpen ? " is-active" : "");
      lyrBtn.title = L("Показать или скрыть текст песни", "Show or hide lyrics panel");
      lyrBtn.setAttribute("aria-label", lyrBtn.title);
      lyrBtn.appendChild(makeSvg(["M4 6h16", "M4 12h12", "M4 18h8"], "pear-pill-ico"));
      const lyrLbl = document.createElement("span");
      lyrLbl.className = "pear-pill-lbl";
      lyrLbl.textContent = L("Текст", "Lyrics");
      lyrBtn.appendChild(lyrLbl);
      lyrBtn.addEventListener("click", () => {
        runtime.lyricsUserToggled = true;
        runtime.lyricsPanelOpen = !runtime.lyricsPanelOpen;
        renderLyricsPanel();
        if (runtime.lyricsPanelOpen) {
          if (!runtime.lyricsData && runtime.ctrl && typeof runtime.ctrl.requestLyrics === "function") {
            if (runtime.ctrl.requestLyrics()) {
              runtime.lyricsLoading = true;
              runtime.lyricsError = "";
              renderLyricsPanel();
            }
          }
          const v = document.querySelector("video");
          runtime.activeLyricIdx = -1;
          if (v) updateActiveLyric(v.currentTime || 0);
        }
        runtime.lastPillsSig = "";
        ensurePlayerBarPills();
      });
      wrap.appendChild(lyrBtn);
    }

    if (isEnabled("video-toggle")) {
      const vt = pCfg("video-toggle");
      const hidden = Boolean(vt.hideVideo);
      const vtBtn = document.createElement("button");
      vtBtn.type = "button";
      vtBtn.className = "pear-pill-btn" + (hidden ? " is-active" : "");
      vtBtn.appendChild(
        hidden
          ? makeSvg(["M9 18V5l12-2v13", "M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6z", "M18 19a3 3 0 1 0 0-6 3 3 0 0 0 0 6z"], "pear-pill-ico")
          : makeSvg(["M23 7l-7 5 7 5V7z", "M14 5H3a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2z"], "pear-pill-ico")
      );
      const vtLbl = document.createElement("span");
      vtLbl.className = "pear-pill-lbl";
      vtLbl.textContent = hidden ? L("Аудио", "Audio") : L("Видео", "Video");
      vtBtn.appendChild(vtLbl);
      vtBtn.title = hidden
        ? L("Переключиться на режим видео", "Switch to Video mode")
        : L("Переключиться на режим только аудио", "Switch to Audio-only mode");
      vtBtn.setAttribute("aria-label", vtBtn.title);
      vtBtn.addEventListener("click", () => {
        const nextHidden = !Boolean(pCfg("video-toggle").hideVideo);
        if (vt.forceSongMode !== false) {
          const avToggle = document.querySelector("ytmusic-av-toggle");
          if (avToggle) {
            const targetBtn = avToggle.querySelector(nextHidden ? ".song-button" : ".video-button");
            const fallbackBtns = avToggle.querySelectorAll("button");
            const btn = targetBtn || fallbackBtns[nextHidden ? 0 : 1];
            if (btn && typeof btn.click === "function") {
              btn.click();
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
        sendIpc({
          type: "updatePluginConfig",
          plugin_id: "video-toggle",
          patch: { hideVideo: nextHidden },
        });
      });
      wrap.appendChild(vtBtn);
    }

    if (isEnabled("downloader")) {
      const fmt = String(pCfg("downloader").format || "mp3").toUpperCase();
      const active = runtime.currentVideoId ? runtime.activeDownloads[runtime.currentVideoId] : null;
      const dlBtn = document.createElement("button");
      dlBtn.type = "button";
      dlBtn.className = "pear-pill-btn";
      dlBtn.appendChild(makeSvg(["M12 3v12", "M7 10l5 5 5-5", "M5 20h14"], "pear-pill-ico pear-pill-ico--dl"));
      const dlLbl = document.createElement("span");
      dlLbl.className = "pear-pill-lbl";
      if (active && active.status !== "done" && active.status !== "error") {
        dlLbl.textContent = active.status === "converting"
          ? L("Конвертация...", "Converting...")
          : Math.round(active.percent || 0) + "%";
        dlBtn.title = L("Нажмите, чтобы отменить загрузку", "Click to cancel download");
        dlBtn.addEventListener("click", () => {
          if (runtime.currentVideoId) {
            sendIpc({ type: "cancelDownload", video_id: runtime.currentVideoId });
          }
        });
      } else {
        dlLbl.textContent = fmt;
        dlBtn.title = L(`Скачать трек (${fmt}) через yt-dlp`, `Download current track (${fmt}) with yt-dlp`);
        dlBtn.addEventListener("click", () => {
          const st = runtime.ctrl && runtime.ctrl.getState ? runtime.ctrl.getState() : null;
          const song = st && st.currentSong;
          if (song && song.videoId && runtime.ctrl) {
            runtime.activeDownloads[song.videoId] = { percent: 0, status: "starting" };
            runtime.lastPillsSig = "";
            ensurePlayerBarPills();
            if (typeof runtime.ctrl.showActionToast === "function") {
              runtime.ctrl.showActionToast(
                L("Скачивание: ", "Downloading: ") + song.title,
                L("Отмена", "Cancel"),
                () => sendIpc({ type: "cancelDownload", video_id: song.videoId }),
                5000
              );
            } else {
              runtime.ctrl.showToast(L("Запуск загрузки: ", "Starting download: ") + song.title, 2000);
            }
            sendIpc({
              type: "downloadSong",
              video_id: song.videoId,
              title: song.title || "",
              artist: song.artist || "",
            });
          }
        });
      }
      dlBtn.setAttribute("aria-label", dlBtn.title);
      dlBtn.appendChild(dlLbl);
      wrap.appendChild(dlBtn);
    }

    for (const ext of window.__PEAR_PLUGINS_EXT__) {
      if (typeof ext.onPlayerBarPills === "function") {
        ext.onPlayerBarPills(wrap, rightControls || targetParent);
      }
    }
    updatePlayerBarPillsAdaptivity();
  }

  function applyCustomOutputDevice(video) {
    const enabled = isEnabled("custom-output-device");
    const sinkId = enabled ? String(pCfg("custom-output-device").sinkId || "") : "";
    if (video && typeof video.setSinkId === "function") {
      const currentSink = typeof video.sinkId === "string" ? video.sinkId : runtime.lastSinkId;
      if (sinkId !== currentSink || (!enabled && runtime.lastSinkId)) {
        runtime.lastSinkId = sinkId;
        video.setSinkId(sinkId).catch(() => {});
      }
    }
    if (runtime.audioCtx && typeof runtime.audioCtx.setSinkId === "function") {
      const ctxSink = typeof runtime.audioCtx.sinkId === "string" ? runtime.audioCtx.sinkId : "";
      if (sinkId !== ctxSink) {
        runtime.audioCtx.setSinkId(sinkId).catch(() => {});
      }
    }
  }

  function applyCaptionsSelector(video) {
    if (!isEnabled("captions-selector")) return;
    const cfg = pCfg("captions-selector");
    const disable = Boolean(cfg.disableCaptions);
    const pref = String(cfg.language || "").trim().toLowerCase();
    const player = document.getElementById("movie_player");
    if (player && typeof player.setOption === "function") {
      try {
        if (disable) {
          if (typeof player.unloadModule === "function") player.unloadModule("captions");
          player.setOption("captions", "track", {});
        } else if (pref) {
          if (typeof player.loadModule === "function") player.loadModule("captions");
          player.setOption("captions", "track", { languageCode: pref });
        }
      } catch (_) {}
    }
    if (!video || !video.textTracks) return;
    for (let i = 0; i < video.textTracks.length; i++) {
      const tr = video.textTracks[i];
      if (disable) {
        tr.mode = "disabled";
      } else if (pref) {
        const lang = String(tr.language || "").toLowerCase();
        tr.mode = lang && lang.startsWith(pref) ? "showing" : "disabled";
      }
    }
  }

  function applyVideoToggleState() {
    const player = document.getElementById("movie_player");
    const vt = pCfg("video-toggle");
    const active = isEnabled("video-toggle") && Boolean(vt.hideVideo) && vt.reduceQualityWhenHidden !== false;
    if (active) {
      if (player && typeof player.setPlaybackQualityRange === "function") {
        try {
          player.setPlaybackQualityRange("small", "small");
          runtime.videoToggleReducedQuality = true;
        } catch (_) {}
      }
    } else if (runtime.videoToggleReducedQuality) {
      runtime.videoToggleReducedQuality = false;
      if (!isEnabled("quality-changer") && player && typeof player.setPlaybackQualityRange === "function") {
        try {
          player.setPlaybackQualityRange("default", "default");
        } catch (_) {}
      }
    }
  }

  function applyQualityChanger() {
    const player = document.getElementById("movie_player");
    if (!isEnabled("quality-changer")) {
      if (runtime.qualityForced) {
        runtime.qualityForced = false;
        const vtForcing =
          isEnabled("video-toggle") &&
          Boolean(pCfg("video-toggle").hideVideo) &&
          pCfg("video-toggle").reduceQualityWhenHidden !== false;
        if (!vtForcing && player && typeof player.setPlaybackQualityRange === "function") {
          try {
            player.setPlaybackQualityRange("default", "default");
          } catch (_) {}
        }
      }
      return;
    }
    if (isEnabled("video-toggle") && Boolean(pCfg("video-toggle").hideVideo) && pCfg("video-toggle").reduceQualityWhenHidden !== false) {
      return;
    }
    const q = String(pCfg("quality-changer").quality || "hd1080");
    if (player && typeof player.setPlaybackQualityRange === "function") {
      try {
        player.setPlaybackQualityRange(q, q);
        runtime.qualityForced = true;
      } catch (_) {}
    }
  }

  function ensureAlbumActions() {
    if (!isEnabled("album-actions")) {
      const old = document.getElementById("pear-album-actions-btn");
      if (old) old.remove();
      return;
    }
    const headers = document.querySelectorAll(
      "ytmusic-detail-header-renderer #buttons, ytmusic-responsive-header-renderer .actions-container, ytmusic-responsive-header-renderer .action-buttons"
    );
    let header = null;
    for (let i = 0; i < headers.length; i++) {
      if (isElementVisible(headers[i])) {
        header = headers[i];
        break;
      }
    }
    if (!header) return;
    let btn = document.getElementById("pear-album-actions-btn");
    if (btn) {
      const span = btn.querySelector("span");
      if (span) span.textContent = L("Перемешать", "Shuffle");
      if (btn.parentElement !== header) header.appendChild(btn);
      return;
    }
    btn = document.createElement("button");
    btn.type = "button";
    btn.id = "pear-album-actions-btn";
    btn.className = "pear-nav-btn";
    btn.appendChild(makeSvg(["M16 3h5v5", "M4 20L21 3", "M21 16v5h-5", "M15 15l6 6", "M4 4l5 5"], "pear-nav-btn-icon"));
    const txt = document.createElement("span");
    txt.textContent = L("Перемешать", "Shuffle");
    btn.appendChild(txt);
    btn.addEventListener("click", () => {
      const parent = btn.parentElement || header;
      const candidates = parent.querySelectorAll("yt-button-renderer button, yt-button-shape button, button");
      let matched = null;
      for (let i = 0; i < candidates.length; i++) {
        const b = candidates[i];
        if (b === btn) continue;
        const label = ((b.getAttribute("aria-label") || "") + " " + (b.textContent || "")).toLowerCase();
        if (label.includes("shuffle") || label.includes("перемеш")) {
          matched = b;
          break;
        }
      }
      if (matched) matched.click();
      else if (runtime.ctrl && typeof runtime.ctrl.shuffle === "function") runtime.ctrl.shuffle();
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
      const targetEl = e.target && e.target.nodeType === 3 ? e.target.parentElement : e.target;
      if (targetEl && targetEl.closest && targetEl.closest("#pear-settings-overlay, #pear-cmd-palette, #pear-lyrics-panel, .pear-popover")) {
        return;
      }
      const v = document.querySelector("video");
      if (!v) return;
      e.preventDefault();
      const step = (Number(pCfg("precise-volume").steps || 2) / 100);
      const delta = e.deltaY < 0 ? step : -step;
      const curLin = window.__PEAR_PLUGINS__ ? window.__PEAR_PLUGINS__.invertVolumeCurve(v.volume) : v.volume;
      const nextLin = Math.max(0, Math.min(1, curLin + delta));
      const nextCurved = window.__PEAR_PLUGINS__ ? window.__PEAR_PLUGINS__.applyVolumeCurve(nextLin) : nextLin;
      markInternalVolumeWrite(nextLin, nextCurved);
      v.volume = nextCurved;
      v.muted = nextLin === 0;
      if (!isEnabled("exponential-volume")) {
        const player = document.getElementById("movie_player");
        if (player && typeof player.setVolume === "function") {
          try {
            player.setVolume(Math.round(nextLin * 100));
          } catch (_) {}
        }
      }
      if (runtime.ctrl) runtime.ctrl.showToast(L("Громкость: ", "Volume: ") + Math.round(nextLin * 100) + "%", 900);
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

  function readYtmDomLyrics() {
    const domNodes = document.querySelectorAll(
      "ytmusic-description-shelf-renderer yt-formatted-string.description, ytmusic-description-shelf-renderer .description"
    );
    for (const n of domNodes) {
      const t = (n.textContent || "").trim();
      if (t.length > 40) return t;
    }
    return "";
  }

  function renderLyricsPanel() {
    if (!document.body) return;
    let panel = document.getElementById("pear-lyrics-panel");
    if (!isEnabled("synced-lyrics")) {
      if (runtime.lyricsDragMove) {
        window.removeEventListener("mousemove", runtime.lyricsDragMove);
        runtime.lyricsDragMove = null;
      }
      if (runtime.lyricsDragUp) {
        window.removeEventListener("mouseup", runtime.lyricsDragUp);
        runtime.lyricsDragUp = null;
      }
      if (panel) panel.remove();
      runtime.lyricsPanelOpen = false;
      runtime.lyricsUserToggled = false;
      runtime.lyricsData = null;
      runtime.lyricsError = "";
      runtime.lyricsLoading = false;
      runtime.activeLyricIdx = -1;
      return;
    }

    const lyrCfg = pCfg("synced-lyrics");
    if (!runtime.lyricsUserToggled) {
      runtime.lyricsPanelOpen = Boolean(lyrCfg.autoOpenPanel);
    }

    if (!panel) {
      panel = document.createElement("div");
      panel.id = "pear-lyrics-panel";
      if (!runtime.lyricsPanelOpen) {
        panel.classList.add("hidden");
      }
      if (lyrCfg.docked) {
        panel.classList.add("docked");
      }
      const header = document.createElement("div");
      header.className = "pear-lyrics-header";

      const titleRow = document.createElement("div");
      titleRow.className = "pear-lyrics-title-row";
      const title = document.createElement("span");
      title.id = "pear-lyrics-title";
      title.textContent = L("Текст песни", "Lyrics");

      const srcSel = document.createElement("select");
      srcSel.id = "pear-lyrics-source-sel";
      srcSel.className = "pear-lyrics-source-sel";
      srcSel.setAttribute("aria-label", L("Источник текста", "Lyrics source"));
      const sources = [
        ["auto", L("Авто", "Auto")],
        ["lrclib", "LRCLIB"],
        ["netease", "NetEase"],
        ["lyrics_ovh", "Lyrics.ovh"],
        ["ytmusic", "YouTube Music"],
      ];
      for (const [val, lbl] of sources) {
        const o = document.createElement("option");
        o.value = val;
        o.textContent = lbl;
        if ((lyrCfg.source || "auto") === val) o.selected = true;
        srcSel.appendChild(o);
      }
      srcSel.addEventListener("change", (e) => {
        e.stopPropagation();
        const nextSrc = srcSel.value || "auto";
        if (runtime.config.plugins["synced-lyrics"]) {
          runtime.config.plugins["synced-lyrics"].source = nextSrc;
        }
        sendIpc({
          type: "updatePluginConfig",
          plugin_id: "synced-lyrics",
          patch: { source: nextSrc },
        });
        runtime.lyricsData = null;
        runtime.lyricsError = "";
        runtime.activeLyricIdx = -1;
        if (nextSrc === "ytmusic") {
          const domText = readYtmDomLyrics();
          runtime.lyricsLoading = false;
          runtime.lyricsData = {
            videoId: runtime.currentVideoId,
            synced: false,
            lines: [],
            plainLyrics: domText || null,
            source: "YouTube Music",
          };
          renderLyricsPanel();
          return;
        }
        if (runtime.ctrl && typeof runtime.ctrl.requestLyrics === "function") {
          runtime.lyricsLoading = runtime.ctrl.requestLyrics(nextSrc);
        }
        renderLyricsPanel();
      });

      titleRow.appendChild(title);
      titleRow.appendChild(srcSel);

      const controls = document.createElement("div");
      controls.className = "pear-lyrics-controls";

      const updateOffset = (delta) => {
        const cur = Number(pCfg("synced-lyrics").timingOffset || 0);
        const next = delta === null ? 0 : Math.round((cur + delta) * 100) / 100;
        if (runtime.config.plugins["synced-lyrics"]) {
          runtime.config.plugins["synced-lyrics"].timingOffset = next;
        }
        sendIpc({
          type: "updatePluginConfig",
          plugin_id: "synced-lyrics",
          patch: { timingOffset: next },
        });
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
      minusBtn.title = L("Сдвинуть текст раньше на 0.25 сек", "Shift lyrics earlier by 0.25s");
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
      offsetVal.title = L("Сбросить сдвиг времени", "Click to reset timing offset");
      offsetVal.addEventListener("click", (e) => {
        e.stopPropagation();
        updateOffset(null);
      });

      const plusBtn = document.createElement("button");
      plusBtn.type = "button";
      plusBtn.className = "pear-pill-btn";
      plusBtn.textContent = "+0.25s";
      plusBtn.title = L("Сдвинуть текст позже на 0.25 сек", "Shift lyrics later by 0.25s");
      plusBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        updateOffset(0.25);
      });

      const dockBtn = document.createElement("button");
      dockBtn.type = "button";
      dockBtn.id = "pear-lyrics-dock-btn";
      dockBtn.className = "pear-pill-btn";
      dockBtn.textContent = lyrCfg.docked ? L("Окно", "Float") : L("Закрепить", "Dock");
      dockBtn.title = L("Переключить закреплённый или плавающий режим", "Toggle docked or floating lyrics panel");
      dockBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        const nextDocked = !panel.classList.contains("docked");
        panel.classList.toggle("docked", nextDocked);
        if (nextDocked) {
          panel.style.left = "";
          panel.style.top = "";
          panel.style.right = "";
          panel.style.bottom = "";
          panel.style.width = "";
          panel.style.height = "";
        }
        dockBtn.textContent = nextDocked ? L("Окно", "Float") : L("Закрепить", "Dock");
        sendIpc({
          type: "updatePluginConfig",
          plugin_id: "synced-lyrics",
          patch: { docked: nextDocked },
        });
      });

      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "pear-pill-btn";
      closeBtn.setAttribute("aria-label", L("Закрыть панель текста", "Close lyrics panel"));
      closeBtn.textContent = "×";
      closeBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        runtime.lyricsUserToggled = true;
        runtime.lyricsPanelOpen = false;
        panel.classList.add("hidden");
        runtime.lastPillsSig = "";
        ensurePlayerBarPills();
      });

      controls.appendChild(minusBtn);
      controls.appendChild(offsetVal);
      controls.appendChild(plusBtn);
      controls.appendChild(dockBtn);
      controls.appendChild(closeBtn);
      header.appendChild(titleRow);
      header.appendChild(controls);

      // Drag support when floating (window listeners attached only while dragging)
      let dragging = false;
      let startX = 0;
      let startY = 0;
      let origLeft = 0;
      let origTop = 0;
      const detachDragListeners = () => {
        if (runtime.lyricsDragMove) {
          window.removeEventListener("mousemove", runtime.lyricsDragMove);
          runtime.lyricsDragMove = null;
        }
        if (runtime.lyricsDragUp) {
          window.removeEventListener("mouseup", runtime.lyricsDragUp);
          runtime.lyricsDragUp = null;
        }
      };
      header.addEventListener("mousedown", (e) => {
        if (panel.classList.contains("docked") || e.target.closest("button, select")) return;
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
        detachDragListeners();
        runtime.lyricsDragMove = (ev) => {
          if (!dragging) return;
          const maxLeft = Math.max(8, window.innerWidth - panel.offsetWidth - 8);
          const maxTop = Math.max(8, window.innerHeight - panel.offsetHeight - 8);
          panel.style.left = Math.max(8, Math.min(maxLeft, origLeft + (ev.clientX - startX))) + "px";
          panel.style.top = Math.max(8, Math.min(maxTop, origTop + (ev.clientY - startY))) + "px";
        };
        runtime.lyricsDragUp = () => {
          dragging = false;
          detachDragListeners();
        };
        window.addEventListener("mousemove", runtime.lyricsDragMove);
        window.addEventListener("mouseup", runtime.lyricsDragUp);
        e.preventDefault();
      });

      const body = document.createElement("div");
      body.id = "pear-lyrics-body";
      body.className = "pear-lyrics-body";
      panel.appendChild(header);
      panel.appendChild(body);
      document.body.appendChild(panel);
    }

    panel.classList.toggle("hidden", !runtime.lyricsPanelOpen);
    panel.classList.toggle("docked", Boolean(lyrCfg.docked));
    const titleEl = document.getElementById("pear-lyrics-title");
    if (titleEl) titleEl.textContent = L("Текст песни", "Lyrics");
    const srcSelEl = document.getElementById("pear-lyrics-source-sel");
    if (srcSelEl && srcSelEl.value !== (lyrCfg.source || "auto")) {
      srcSelEl.value = lyrCfg.source || "auto";
    }
    const dockBtnEl = document.getElementById("pear-lyrics-dock-btn");
    if (dockBtnEl) dockBtnEl.textContent = lyrCfg.docked ? L("Окно", "Float") : L("Закрепить", "Dock");
    const offEl = document.getElementById("pear-lyrics-offset-val");
    if (offEl) {
      const curOff = Number(lyrCfg.timingOffset || 0);
      offEl.textContent = (curOff >= 0 ? "+" : "") + curOff.toFixed(2) + "s";
      offEl.title = L("Сбросить сдвиг времени", "Click to reset timing offset");
    }
    const srcOptAuto = srcSelEl && srcSelEl.querySelector("option[value='auto']");
    if (srcOptAuto) srcOptAuto.textContent = L("Авто", "Auto");

    const body = document.getElementById("pear-lyrics-body");
    if (!body) return;
    while (body.firstChild) body.removeChild(body.firstChild);

    if (runtime.lyricsLoading) {
      const msg = document.createElement("div");
      msg.className = "pear-lyric-state";
      msg.textContent = L("Загрузка текста...", "Loading lyrics...");
      body.appendChild(msg);
      return;
    }
    if (runtime.lyricsError) {
      const err = document.createElement("div");
      err.className = "pear-lyric-state pear-lyric-state--error";
      err.textContent = L(
        "Не удалось загрузить текст: " + runtime.lyricsError + ". Выберите другой источник выше.",
        "Could not load lyrics: " + runtime.lyricsError + ". Try another source above."
      );
      body.appendChild(err);
      return;
    }

    const data = runtime.lyricsData;
    if (!data) {
      const msg = document.createElement("div");
      msg.className = "pear-lyric-state";
      msg.textContent = L(
        "Включите трек, чтобы загрузить текст песни.",
        "Play a track to load lyrics."
      );
      body.appendChild(msg);
      return;
    }
    if (data.synced && Array.isArray(data.lines) && data.lines.length) {
      const showCodes = Boolean(pCfg("synced-lyrics").showTimeCodes);
      data.lines.forEach((line, idx) => {
        const row = document.createElement("button");
        row.type = "button";
        row.className = "pear-lyric-line";
        row.setAttribute("data-idx", String(idx));
        const mins = String(Math.floor(line.timeSecs / 60)).padStart(2, "0");
        const secs = String(Math.floor(line.timeSecs % 60)).padStart(2, "0");
        row.textContent = (showCodes ? `[${mins}:${secs}] ` : "") + (line.text || "♪");
        const seekLyric = () => {
          const off = Number(pCfg("synced-lyrics").timingOffset || 0);
          if (runtime.ctrl) runtime.ctrl.seekTo(Math.max(0, line.timeSecs - off));
        };
        row.addEventListener("click", seekLyric);
        body.appendChild(row);
      });
    } else if (data.plainLyrics && pCfg("synced-lyrics").showLyricsEvenIfInexact !== false) {
      const pre = document.createElement("div");
      pre.className = "pear-lyric-line";
      pre.textContent = data.plainLyrics;
      body.appendChild(pre);
    } else {
      const none = document.createElement("div");
      none.className = "pear-lyric-state";
      none.textContent = L(
        "Текст не найден. Попробуйте выбрать другой источник в списке выше.",
        "No lyrics found. Try choosing another source above."
      );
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
      if (isAct && typeof body.scrollTo === "function") {
        const targetTop = Math.max(0, el.offsetTop - (body.clientHeight / 2) + (el.offsetHeight / 2));
        body.scrollTo({ top: targetTop, behavior: "smooth" });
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
    const fuiMode = String(pCfg("visualizer").style || "bars") === "fui-ring";
    if (!isEnabled("visualizer") || !runtime.analyserNode || !v || v.paused || document.hidden) {
      if (canvas) {
        if (!isEnabled("visualizer")) {
          canvas.remove();
        } else {
          canvas.classList.toggle("pear-viz-fui", fuiMode);
          const ctx = canvas.getContext("2d");
          if (ctx) ctx.clearRect(0, 0, canvas.width, canvas.height);
        }
      }
      return;
    }
    if (!canvas && document.body) {
      canvas = document.createElement("canvas");
      canvas.id = "pear-visualizer-canvas";
      document.body.appendChild(canvas);
    }
    if (!canvas) return;
    canvas.classList.toggle("pear-viz-fui", fuiMode);
    if (fuiMode) {
      if (canvas.width !== 168 || canvas.height !== 168) {
        canvas.width = 168;
        canvas.height = 168;
      }
    } else if (canvas.width !== 640 || canvas.height !== 64) {
      canvas.width = 640;
      canvas.height = 64;
    }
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
      const accent = runtime.cachedAccent || "#4cc764";

      if (fuiMode) {
        const cx = canvas.width / 2;
        const cy = canvas.height / 2;
        const innerR = 38;
        const maxBar = 28;
        const count = Math.min(48, bins.length);
        let peak = 0;
        let bass = 0;
        for (let i = 0; i < count; i++) {
          if (bins[i] > peak) peak = bins[i];
          if (i < 6) bass += bins[i];
        }
        const bassNorm = (bass / (6 * 255));
        const peakNorm = peak / 255;
        runtime.vizPeakHold = Math.max(peakNorm, runtime.vizPeakHold * 0.94);

        // Reticle guide rings
        ctx.strokeStyle = "rgba(255, 255, 255, 0.14)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.arc(cx, cy, innerR - 4, 0, Math.PI * 2);
        ctx.stroke();

        // Bass energy inner ring
        ctx.strokeStyle = accent;
        ctx.globalAlpha = 0.25 + bassNorm * 0.55;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(cx, cy, innerR - 8 + bassNorm * 3, 0, Math.PI * 2);
        ctx.stroke();
        ctx.globalAlpha = 1;

        // Peak-hold outer arc
        ctx.strokeStyle = accent;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(cx, cy, innerR + maxBar + 6, -Math.PI / 2, -Math.PI / 2 + Math.PI * 2 * runtime.vizPeakHold);
        ctx.stroke();

        // Radial spectrum bars
        ctx.strokeStyle = accent;
        ctx.lineWidth = 2;
        for (let i = 0; i < count; i++) {
          const angle = (i / count) * Math.PI * 2 - Math.PI / 2;
          const len = 3 + (bins[i] / 255) * maxBar;
          const x1 = cx + Math.cos(angle) * innerR;
          const y1 = cy + Math.sin(angle) * innerR;
          const x2 = cx + Math.cos(angle) * (innerR + len);
          const y2 = cy + Math.sin(angle) * (innerR + len);
          ctx.beginPath();
          ctx.moveTo(x1, y1);
          ctx.lineTo(x2, y2);
          ctx.stroke();
        }

        // Numeric dB readout
        const db = peakNorm > 0.005 ? Math.round(20 * Math.log10(peakNorm)) : -48;
        ctx.fillStyle = "#e9eef5";
        ctx.font = "600 11px Consolas, monospace";
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(`${db} dB`, cx, cy);
      } else {
        const barW = canvas.width / bins.length;
        ctx.fillStyle = accent;
        for (let i = 0; i < bins.length; i++) {
          const h = (bins[i] / 255) * canvas.height;
          ctx.fillRect(i * barW, canvas.height - h, Math.max(2, barW - 2), h);
        }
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
      if (!isEnabled("album-color-theme") && !isEnabled("ambient-mode")) return;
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
          r = Math.round(r / count) / 255;
          g = Math.round(g / count) / 255;
          b = Math.round(b / count) / 255;
          const max = Math.max(r, g, b);
          const min = Math.min(r, g, b);
          let h = 0;
          let s = 0;
          let l = (max + min) / 2;
          if (max !== min) {
            const d = max - min;
            s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
            if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
            else if (max === g) h = (b - r) / d + 2;
            else h = (r - g) / d + 4;
            h /= 6;
          }
          s = Math.max(0.28, Math.min(0.85, s));
          l = Math.max(0.42, Math.min(0.72, l));
          const hue2rgb = (p, q, t) => {
            let tt = t;
            if (tt < 0) tt += 1;
            if (tt > 1) tt -= 1;
            if (tt < 1 / 6) return p + (q - p) * 6 * tt;
            if (tt < 1 / 2) return q;
            if (tt < 2 / 3) return p + (q - p) * (2 / 3 - tt) * 6;
            return p;
          };
          const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
          const p = 2 * l - q;
          const cr = Math.round(hue2rgb(p, q, h + 1 / 3) * 255);
          const cg = Math.round(hue2rgb(p, q, h) * 255);
          const cb = Math.round(hue2rgb(p, q, h - 1 / 3) * 255);
          const accent = `rgb(${cr}, ${cg}, ${cb})`;
          runtime.cachedAccent = accent;
          document.documentElement.style.setProperty("--pear-album-accent", accent);
          document.documentElement.style.setProperty("--pear-album-glow", `rgba(${cr}, ${cg}, ${cb}, 0.28)`);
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
    const code = e.code || "";
    let k = "";
    if (/^Key[A-Z]$/.test(code)) k = code.slice(3).toLowerCase();
    else if (/^Digit[0-9]$/.test(code)) k = code.slice(5);
    else if (/^F([1-9]|1[0-2])$/.test(code)) k = code.toLowerCase();
    else if (code === "Space") k = "space";
    else if (code === "ArrowLeft") k = "left";
    else if (code === "ArrowRight") k = "right";
    else if (code === "ArrowUp") k = "up";
    else if (code === "ArrowDown") k = "down";
    else {
      k = (e.key || "").toLowerCase();
      if (k === " ") k = "space";
      else if (k === "arrowleft") k = "left";
      else if (k === "arrowright") k = "right";
      else if (k === "arrowup") k = "up";
      else if (k === "arrowdown") k = "down";
    }
    if (!["control", "shift", "alt", "meta"].includes(k) && k) {
      parts.push(k);
    }
    return parts.join("+");
  }

  function normalizeAccelSpec(spec) {
    if (!spec || typeof spec !== "string") return "";
    const modOrder = ["ctrl", "shift", "alt", "super"];
    const mods = new Set();
    let mainKey = "";
    for (const raw of spec.split("+")) {
      const t = raw.trim().toLowerCase();
      if (!t) continue;
      if (t === "ctrl" || t === "control" || t === "commandorcontrol" || t === "cmdorctrl") mods.add("ctrl");
      else if (t === "shift") mods.add("shift");
      else if (t === "alt" || t === "option") mods.add("alt");
      else if (t === "super" || t === "meta" || t === "cmd" || t === "command" || t === "win") mods.add("super");
      else if (t === "arrowleft") mainKey = "left";
      else if (t === "arrowright") mainKey = "right";
      else if (t === "arrowup") mainKey = "up";
      else if (t === "arrowdown") mainKey = "down";
      else mainKey = t;
    }
    const parts = modOrder.filter((m) => mods.has(m));
    if (mainKey) parts.push(mainKey);
    return parts.join("+");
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
      applyVideoToggleState();
      applyQualityChanger();
      if (!isEnabled("picture-in-picture") && document.pictureInPictureElement && typeof document.exitPictureInPicture === "function") {
        document.exitPictureInPicture().catch(() => {});
      }
      if (isEnabled("album-color-theme") || isEnabled("ambient-mode")) {
        const st = runtime.ctrl && runtime.ctrl.getState ? runtime.ctrl.getState() : null;
        if (st && st.currentSong && st.currentSong.imageSrc) {
          sampleAlbumColor(st.currentSong.imageSrc);
        }
      }
      if (isEnabled("sponsorblock") && runtime.currentVideoId) {
        const sbCfg = pCfg("sponsorblock");
        const cats = Array.isArray(sbCfg.categories) ? sbCfg.categories.slice().sort().join(",") : "";
        const sbSig = `${runtime.currentVideoId}|${cats}|${sbCfg.apiURL || ""}`;
        if (sbSig !== runtime.sbQuerySig) {
          runtime.sbQuerySig = sbSig;
          sendIpc({ type: "sponsorBlockLookup", video_id: runtime.currentVideoId });
        }
      } else if (!isEnabled("sponsorblock")) {
        runtime.sbSegments = [];
        runtime.sbVideoId = "";
        runtime.sbQuerySig = "";
        renderSponsorBlockBar();
      }
      if (
        isEnabled("synced-lyrics") &&
        !runtime.lyricsData &&
        !runtime.lyricsLoading &&
        !runtime.lyricsError &&
        runtime.currentVideoId &&
        runtime.ctrl &&
        typeof runtime.ctrl.requestLyrics === "function"
      ) {
        if (runtime.ctrl.requestLyrics()) {
          runtime.lyricsLoading = true;
          runtime.lyricsError = "";
          renderLyricsPanel();
        }
      }
      if (!isEnabled("crossfade") && (runtime.crossfadeTimer || runtime.fadingOutActive || runtime.pendingFadeIn)) {
        if (runtime.crossfadeTimer) {
          clearInterval(runtime.crossfadeTimer);
          runtime.crossfadeTimer = null;
        }
        const vRestore = document.querySelector("video");
        if (vRestore && runtime.userTargetVolume !== null) {
          setCrossfadeVolume(vRestore, runtime.userTargetVolume);
        }
        runtime.fadingOutActive = false;
        runtime.pendingFadeIn = false;
        runtime.fadeOutFloorVol = null;
        runtime.userTargetVolume = null;
        window.__PEAR_CROSSFADE_ACTIVE__ = false;
        if (!window.__PEAR_SLEEP_FADE_ACTIVE__) {
          window.__PEAR_INTERNAL_FADE__ = false;
        }
      }
      const v = document.querySelector("video");
      if (v) {
        ensureAudioGraph(v);
        applyCustomOutputDevice(v);
        applyCaptionsSelector(v);
        if (!isEnabled("skip-silences")) {
          runtime.silenceSkipping = false;
          runtime.silenceSinceMs = 0;
        }
        const nextRate = isEnabled("playback-speed") ? Number(pCfg("playback-speed").playbackSpeed || 1.0) : 1.0;
        if (!runtime.silenceSkipping && Number.isFinite(nextRate) && Math.abs(v.playbackRate - nextRate) > 0.01) {
          v.playbackRate = nextRate;
        }
        const varispeed = isEnabled("playback-speed") && Boolean(pCfg("playback-speed").varispeed);
        v.preservesPitch = !varispeed;
        v.webkitPreservesPitch = !varispeed;
      }
      updateVisualizerLoop();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onConfig === "function") ext.onConfig(runtime.config, runtime.ctrl, runtime);
      }
    },
    ensureUiAttached() {
      ensureNavbarControls();
      ensurePlayerBarPills();
      ensureAlbumActions();
      setupPreciseVolumeWheel();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onEnsureUi === "function") ext.onEnsureUi(runtime.config, runtime.ctrl, runtime);
      }
    },
    onVideoAttached(video) {
      if (isEnabled("disable-autoplay") && !runtime.coldStartPaused && video && !video.paused) {
        runtime.coldStartPaused = true;
        setTimeout(() => video.pause(), 50);
      }
      if (video && !video.__pearPipEventsBound) {
        video.__pearPipEventsBound = true;
        const onPipChange = () => {
          runtime.lastPillsSig = "";
          ensurePlayerBarPills();
        };
        video.addEventListener("enterpictureinpicture", onPipChange);
        video.addEventListener("leavepictureinpicture", onPipChange);
      }
      if (isEnabled("playback-speed")) {
        if (!runtime.silenceSkipping) {
          video.playbackRate = Number(pCfg("playback-speed").playbackSpeed || 1.0);
        }
        const varispeed = Boolean(pCfg("playback-speed").varispeed);
        video.preservesPitch = !varispeed;
        video.webkitPreservesPitch = !varispeed;
      } else {
        video.preservesPitch = true;
        video.webkitPreservesPitch = true;
      }
      if (video && !video.__pearVolCancelBound) {
        video.__pearVolCancelBound = true;
        if (runtime.knownUserVolume === null && video.volume > 0.05) {
          runtime.knownUserVolume = video.volume;
        }
        video.addEventListener("volumechange", () => {
          if (window.__PEAR_SLEEP_FADE_ACTIVE__) return;
          const isOurs =
            runtime.lastCrossfadeVol >= 0 &&
            Math.abs(video.volume - runtime.lastCrossfadeVol) <= 0.025 &&
            (performance.now() - runtime.lastCrossfadeSetAt) < 400;
          if (isOurs) return;
          if (video.volume > 0) {
            runtime.knownUserVolume = video.volume;
          }
          if (runtime.crossfadeTimer) {
            clearInterval(runtime.crossfadeTimer);
            runtime.crossfadeTimer = null;
            runtime.userTargetVolume = null;
          }
          if (runtime.fadingOutActive) {
            runtime.userTargetVolume = video.volume;
            runtime.fadeOutFloorVol = video.volume;
          }
        });
      }
      ensureAudioGraph(video);
      applyCustomOutputDevice(video);
      applyCaptionsSelector(video);
      applyVideoToggleState();
      applyQualityChanger();
      renderSponsorBlockBar();
      if (runtime.pipModeActive) renderPipOverlay();
      updateVisualizerLoop();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onVideoAttached === "function") ext.onVideoAttached(video, runtime.config, runtime.ctrl);
      }
    },
    onPlaybackChanged(isPlaying, video) {
      if (isPlaying) {
        const v = video || document.querySelector("video");
        if (isEnabled("disable-autoplay") && !runtime.coldStartPaused && v) {
          runtime.coldStartPaused = true;
          setTimeout(() => v.pause(), 50);
          return;
        }
        if (v) ensureAudioGraph(v);
        ensureAudioContextRunning();
      } else {
        if (video && video.ended && runtime.fadingOutActive) {
          runtime.fadingOutActive = false;
          const restore = runtime.userTargetVolume;
          runtime.fadeOutFloorVol = null;
          runtime.userTargetVolume = null;
          window.__PEAR_CROSSFADE_ACTIVE__ = false;
          if (!window.__PEAR_SLEEP_FADE_ACTIVE__) {
            window.__PEAR_INTERNAL_FADE__ = false;
          }
          if (restore !== null) {
            setCrossfadeVolume(video, restore);
          }
        }
        suspendAudioContextSafe();
      }
      if (runtime.pipModeActive) {
        renderPipOverlay();
      }
      updateVisualizerLoop();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onPlaybackChanged === "function") ext.onPlaybackChanged(isPlaying, video);
      }
    },
    onVisibilityChanged(hidden) {
      syncClockTimer();
      updateVisualizerLoop();
      if (hidden) {
        if (runtime.navResizeObserver) {
          runtime.navResizeObserver.disconnect();
          runtime.navResizeObserver = null;
          runtime.navObservedEls = null;
        }
      } else {
        if (ensureNavbarObservers()) scheduleNavbarAdaptivity();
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
      if (runtime.preampNode && typeof preampDb === "number" && Number.isFinite(preampDb)) {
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
        normAnalyserNode: runtime.normAnalyserNode,
        normGainNode: runtime.normGainNode,
        eqFilters: runtime.eqFilters,
        preampNode: runtime.preampNode,
      };
    },
    checkAutoConfirmDialog() {
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.checkAutoConfirmDialog === "function") ext.checkAutoConfirmDialog();
      }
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
      if (!enabled) {
        scheduleCompactExitReattach();
      }
    },
    onPipModeChanged(enabled) {
      runtime.pipModeActive = Boolean(enabled);
      renderPipOverlay();
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onPipModeChanged === "function") ext.onPipModeChanged(runtime.pipModeActive);
      }
      if (!enabled) {
        scheduleCompactExitReattach();
      } else {
        runtime.lastPillsSig = "";
        ensurePlayerBarPills();
      }
    },
    onVolumeChanged(vol, muted) {
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onVolumeChanged === "function") ext.onVolumeChanged(vol, muted);
      }
    },
    refreshPills() {
      runtime.lastPillsSig = "";
      ensurePlayerBarPills();
    },
    onSongChanged(song) {
      runtime.currentVideoId = (song && song.videoId) || "";
      runtime.dislikedSkippedId = "";
      runtime.sbSegments = [];
      runtime.sbVideoId = "";
      const sbCfgNow = pCfg("sponsorblock");
      const sbCatsNow = Array.isArray(sbCfgNow.categories) ? sbCfgNow.categories.slice().sort().join(",") : "";
      runtime.sbQuerySig = isEnabled("sponsorblock") && runtime.currentVideoId
        ? `${runtime.currentVideoId}|${sbCatsNow}|${sbCfgNow.apiURL || ""}`
        : "";
      runtime.lastSkippedKey = "";
      runtime.skippedUndoKeys.clear();
      runtime.lyricsData = null;
      runtime.lyricsError = "";
      runtime.lyricsLoading = isEnabled("synced-lyrics");
      runtime.activeLyricIdx = -1;
      runtime.silenceSinceMs = 0;
      if (runtime.silenceSkipping) {
        runtime.silenceSkipping = false;
        const vSil = document.querySelector("video");
        if (vSil) {
          vSil.playbackRate = isEnabled("playback-speed") ? Number(pCfg("playback-speed").playbackSpeed || 1.0) : 1.0;
        }
      }
      renderLyricsPanel();
      if (song && song.imageSrc) sampleAlbumColor(song.imageSrc);
      renderSponsorBlockBar();
      ensurePlayerBarPills();
      if (runtime.pipModeActive) renderPipOverlay();
      if (isEnabled("crossfade")) {
        const v = document.querySelector("video");
        if (v) {
          const fadeOutSecs = Math.max(0, Math.min(8, parseFadeMs(pCfg("crossfade").fadeOutMs, 1500) / 1000));
          const inOldTail =
            fadeOutSecs > 0 &&
            (v.currentTime || 0) > 3 &&
            Number.isFinite(v.duration) &&
            (v.duration - (v.currentTime || 0)) <= fadeOutSecs + 2.0;
          if (inOldTail) {
            // Prefetch fired while the previous track is still fading out; wait for track start.
            runtime.pendingFadeIn = true;
          } else {
            startCrossfadeFadeIn(v);
          }
        }
      } else {
        runtime.fadingOutActive = false;
        runtime.pendingFadeIn = false;
        runtime.fadeOutFloorVol = null;
      }
      for (const ext of window.__PEAR_PLUGINS_EXT__) {
        if (typeof ext.onSongChanged === "function") ext.onSongChanged(song, runtime.config, runtime.ctrl);
      }
    },
    onTimeUpdate(elapsed, video) {
      if (
        video &&
        !runtime.fadingOutActive &&
        !runtime.crossfadeTimer &&
        !runtime.pendingFadeIn &&
        video.volume > 0.02
      ) {
        runtime.knownUserVolume = video.volume;
      }
      // Crossfade fade-out / delayed fade-in
      if (isEnabled("crossfade") && video && Number.isFinite(video.duration) && video.duration > 10) {
        const fadeOutSecs = Math.max(0, Math.min(8, parseFadeMs(pCfg("crossfade").fadeOutMs, 1500) / 1000));
        const remaining = video.duration - elapsed;
        if ((runtime.pendingFadeIn || runtime.fadingOutActive) && elapsed < 2.5) {
          startCrossfadeFadeIn(video);
        } else if (fadeOutSecs > 0.2 && remaining > 0 && remaining <= fadeOutSecs && !runtime.crossfadeTimer) {
          if (!runtime.fadingOutActive) {
            runtime.fadingOutActive = true;
            runtime.userTargetVolume = resolveCrossfadeTargetVol(video);
            runtime.fadeOutFloorVol = Math.min(
              runtime.userTargetVolume,
              video.volume > 0.02 ? video.volume : runtime.userTargetVolume
            );
          }
          const norm = Math.max(0, Math.min(1, remaining / fadeOutSecs));
          const desired = Math.max(0.015, runtime.userTargetVolume * Math.pow(norm, 1.4));
          const monotonic = Math.min(
            runtime.fadeOutFloorVol !== null ? runtime.fadeOutFloorVol : runtime.userTargetVolume,
            desired
          );
          runtime.fadeOutFloorVol = monotonic;
          setCrossfadeVolume(video, monotonic);
        } else if (runtime.fadingOutActive && elapsed > 3.0 && remaining > fadeOutSecs + 0.5) {
          runtime.fadingOutActive = false;
          runtime.fadeOutFloorVol = null;
          if (runtime.userTargetVolume !== null) {
            setCrossfadeVolume(video, runtime.userTargetVolume);
            runtime.userTargetVolume = null;
          }
        }
      }
      if (runtime.pipModeActive) {
        const pipSeek = document.getElementById("pear-pip-seek");
        const pipCur = document.getElementById("pear-pip-cur");
        const pipDur = document.getElementById("pear-pip-dur");
        if (pipSeek && pipSeek.dataset.dragging !== "1" && video && Number.isFinite(video.duration) && video.duration > 0) {
          pipSeek.value = String(Math.round((elapsed / video.duration) * 100));
          if (pipCur) pipCur.textContent = formatShortTime(elapsed);
          if (pipDur) pipDur.textContent = formatShortTime(video.duration);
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
                    L("Пропущен сегмент: ", "Skipped segment: ") + seg.category,
                    L("Отменить", "Undo"),
                    () => {
                      runtime.skippedUndoKeys.add(key);
                      const vNow = document.querySelector("video");
                      if (vNow) vNow.currentTime = seg.start;
                    },
                    3500
                  );
                } else {
                  runtime.ctrl.showToast(L("Пропущен сегмент: ", "Skipped segment: ") + seg.category, 1800);
                }
              }
            }
            break;
          }
        }
      }
      // Skip silences (full fftSize buffer + 350ms continuous silence threshold; skip when muted/very quiet)
      if (isEnabled("skip-silences") && runtime.analyserNode && video && !video.paused && !video.muted && video.volume >= 0.05) {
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
        const scaledDev = maxDev / Math.max(video.volume || 0, 0.05);
        if (scaledDev < 2) {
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
        runtime.ctrl.showToast(L("Пропуск дизлайкнутого трека", "Skipping disliked song"), 1500);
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
      runtime.lyricsLoading = false;
      if (result && typeof result.source === "string" && result.source.startsWith("error:")) {
        runtime.lyricsError = result.source.slice(6);
        runtime.lyricsData = null;
        runtime.activeLyricIdx = -1;
        renderLyricsPanel();
        return;
      }
      runtime.lyricsError = "";
      const hasLrc = result && ((result.synced && Array.isArray(result.lines) && result.lines.length) || result.plainLyrics);
      const selectedSrc = String(pCfg("synced-lyrics").source || "auto");
      if (!hasLrc && (selectedSrc === "auto" || selectedSrc === "ytmusic")) {
        const domText = readYtmDomLyrics();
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
      const n = Number(linear);
      if (!Number.isFinite(n)) return 0;
      if (!isEnabled("exponential-volume")) return Math.max(0, Math.min(1, n));
      return Math.pow(Math.max(0, Math.min(1, n)), 2.2);
    },
    invertVolumeCurve(curved) {
      const n = Number(curved);
      if (!Number.isFinite(n)) return 0;
      if (!isEnabled("exponential-volume")) return Math.max(0, Math.min(1, n));
      return Math.pow(Math.max(0, Math.min(1, n)), 1 / 2.2);
    },
  };
})();
