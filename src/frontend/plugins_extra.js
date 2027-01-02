// RipePear - Extended Convenience & UX Plugins (Trusted-Types-Safe)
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

  function sendIpc(payload) {
    if (typeof __pearInternalPostIpc === "function") {
      __pearInternalPostIpc(payload);
    }
  }

  function isRu() {
    const ctrl = getCtrl();
    const st = ctrl && ctrl.getState ? ctrl.getState() : null;
    return Boolean(st && st.bootstrap && st.bootstrap.lang === "ru");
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
  window.__PEAR_CLOSE_POPOVER__ = closePopover;

  document.addEventListener("click", (e) => {
    const targetEl = e.target && e.target.nodeType === 3 ? e.target.parentElement : e.target;
    if (activePopover && !activePopover.contains(e.target) && !(targetEl && targetEl.closest && targetEl.closest(".pear-pill-btn"))) {
      closePopover();
    }
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && activePopover) {
      e.stopImmediatePropagation();
      closePopover();
    }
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
    pop.setAttribute("role", "dialog");
    const first = pop.querySelector("button, input, select, textarea, [tabindex]");
    if (first && typeof first.focus === "function") first.focus();
  }

  // =========================================================================
  // 1. Sleep Timer
  // =========================================================================
  const sleepState = {
    mode: "off", // "off" | "countdown" | "end-of-track"
    endAtMs: 0,
    totalMs: 0,
    timerId: null,
    preFadeVol: null,
    lastPillText: "",
  };

  function sleepDefaultLabel() {
    return L("Таймер", "Timer");
  }

  function setSleepPillVisual(text, progress) {
    if (document.hidden) return;
    const btn = document.getElementById("pear-sleep-pill");
    if (!btn) return;
    const lbl = btn.querySelector(".pear-sleep-lbl");
    if (lbl) lbl.textContent = text;
    btn.classList.toggle("is-active", sleepState.mode !== "off");
    btn.style.setProperty("--pear-timer-progress", String(Math.max(0, Math.min(1, progress || 0))));
  }

  function markInternalVolumeWrite(linear, curved) {
    const ctrl = getCtrl();
    if (ctrl && typeof ctrl.markInternalVolume === "function") {
      ctrl.markInternalVolume(linear, curved);
      return;
    }
    window.__PEAR_LAST_LINEAR_VOL__ = linear;
    window.__PEAR_LAST_CURVED_VOL__ = curved;
    window.__PEAR_INTERNAL_VOLUME__ = true;
  }

  function restoreCurvedVolume(video, curved) {
    if (!video || !Number.isFinite(curved)) return;
    const plugins = getPlugins();
    const linear = plugins && typeof plugins.invertVolumeCurve === "function"
      ? plugins.invertVolumeCurve(curved)
      : curved;
    markInternalVolumeWrite(linear, curved);
    video.volume = curved;
  }

  function stopSleepTimer(restoreVol) {
    if (sleepState.timerId) {
      clearInterval(sleepState.timerId);
      sleepState.timerId = null;
    }
    if (restoreVol && sleepState.preFadeVol !== null) {
      const v = document.querySelector("video");
      if (v) restoreCurvedVolume(v, sleepState.preFadeVol);
    }
    window.__PEAR_SLEEP_FADE_ACTIVE__ = false;
    if (!window.__PEAR_CROSSFADE_ACTIVE__) {
      window.__PEAR_INTERNAL_FADE__ = false;
    }
    sleepState.mode = "off";
    sleepState.endAtMs = 0;
    sleepState.totalMs = 0;
    sleepState.preFadeVol = null;
    sleepState.lastPillText = "";
    setSleepPillVisual(sleepDefaultLabel(), 0);
  }

  function startSleepCountdown(minutes) {
    if (!isEnabled("sleep-timer")) return;
    stopSleepTimer(true);
    const mins = Math.max(1, Math.min(480, Number(minutes) || 30));
    sleepState.mode = "countdown";
    sleepState.totalMs = mins * 60_000;
    sleepState.endAtMs = Date.now() + sleepState.totalMs;
    const ctrl = getCtrl();
    if (ctrl) ctrl.showToast(L(`Таймер сна: ${mins} мин`, `Sleep timer set for ${mins}m`), 2200);

    const tick = () => {
      if (!isEnabled("sleep-timer")) {
        stopSleepTimer(true);
        return;
      }
      const remMs = sleepState.endAtMs - Date.now();
      if (remMs <= 0) {
        const v = document.querySelector("video");
        const restore = sleepState.preFadeVol;
        stopSleepTimer(false);
        if (v) {
          v.pause();
          if (restore !== null) restoreCurvedVolume(v, restore);
        } else if (ctrl) {
          ctrl.pause();
        }
        if (ctrl) ctrl.showToast(L("Таймер сна завершён: пауза", "Sleep timer finished: playback paused"), 3000);
        return;
      }
      const txt = formatTime(Math.ceil(remMs / 1000));
      sleepState.lastPillText = txt;
      const ratio = sleepState.totalMs > 0 ? remMs / sleepState.totalMs : 0;
      setSleepPillVisual(txt, ratio);

      const fadeEnabled = pCfg("sleep-timer").fadeOut !== false;
      if (fadeEnabled && remMs <= 10_000) {
        const v = document.querySelector("video");
        if (v) {
          if (sleepState.preFadeVol === null) sleepState.preFadeVol = v.volume;
          window.__PEAR_SLEEP_FADE_ACTIVE__ = true;
          window.__PEAR_INTERNAL_FADE__ = true;
          if (sleepState.preFadeVol <= 0.001) {
            v.volume = 0;
          } else {
            v.volume = Math.min(sleepState.preFadeVol, Math.max(0, sleepState.preFadeVol * (remMs / 10_000)));
          }
        }
      }
    };
    tick();
    sleepState.timerId = setInterval(tick, 1000);
  }

  function startSleepEndOfTrack() {
    if (!isEnabled("sleep-timer")) return;
    stopSleepTimer(true);
    sleepState.mode = "end-of-track";
    sleepState.lastPillText = L("Конец", "End");
    setSleepPillVisual(sleepState.lastPillText, 1);
    const ctrl = getCtrl();
    if (ctrl) ctrl.showToast(L("Пауза в конце текущего трека", "Playback will pause after this track"), 2400);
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
      root.addEventListener("mousedown", (e) => {
        if (e.button !== 0) return;
        if (e.target && e.target.closest && e.target.closest("button, input, a, select, .pear-resize-handle")) return;
        e.preventDefault();
        sendIpc({ type: "dragWindow" });
      });

      for (const dir of ["n", "s", "e", "w", "ne", "nw", "se", "sw"]) {
        const handle = el("div", `pear-resize-handle pear-resize-${dir}`);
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

      const row = el("div", "pear-mini-row");
      const art = el("img", "pear-mini-art");
      art.id = "pear-mini-art";
      art.alt = L("Обложка альбома", "Album art");
      art.onerror = () => { art.style.opacity = "0"; };
      art.onload = () => { art.style.opacity = "1"; };

      const meta = el("div", "pear-mini-meta");
      const titleEl = el("div", "pear-mini-title", L("Ничего не играет", "Nothing playing"));
      titleEl.id = "pear-mini-title";
      const artistEl = el("div", "pear-mini-artist", "YouTube Music");
      artistEl.id = "pear-mini-artist";
      meta.appendChild(titleEl);
      meta.appendChild(artistEl);

      const controls = el("div", "pear-mini-controls");
      const prevBtn = el("button", "pear-mini-btn");
      prevBtn.type = "button";
      prevBtn.setAttribute("aria-label", L("Предыдущий трек", "Previous track"));
      prevBtn.appendChild(makeSvg(["M19 20L9 12l10-8v16z", "M5 19V5"], "pear-pill-ico"));
      prevBtn.addEventListener("click", () => ctrl && ctrl.previous());

      const playBtn = el("button", "pear-mini-btn pear-mini-btn--primary");
      playBtn.id = "pear-mini-play";
      playBtn.type = "button";
      playBtn.setAttribute("aria-label", L("Пауза или воспроизведение", "Play or Pause"));
      playBtn.appendChild(makeSvg(["M6 4l14 8-14 8V4z"], "pear-pill-ico"));
      playBtn.addEventListener("click", () => ctrl && ctrl.togglePlay());

      const nextBtn = el("button", "pear-mini-btn");
      nextBtn.type = "button";
      nextBtn.setAttribute("aria-label", L("Следующий трек", "Next track"));
      nextBtn.appendChild(makeSvg(["M5 4l10 8-10 8V4z", "M19 5v14"], "pear-pill-ico"));
      nextBtn.addEventListener("click", () => ctrl && ctrl.next());

      const expandBtn = el("button", "pear-mini-btn");
      expandBtn.type = "button";
      expandBtn.title = L("Выйти из мини-плеера (Esc)", "Exit Mini Player (Esc)");
      expandBtn.setAttribute("aria-label", expandBtn.title);
      expandBtn.appendChild(makeSvg(["M15 3h6v6", "M9 21H3v-6", "M21 3l-7 7", "M3 21l7-7"], "pear-pill-ico"));
      expandBtn.addEventListener("click", () => {
        sendIpc({ type: "setMiniPlayer", enabled: false });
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
      vol.setAttribute("aria-label", L("Громкость", "Volume"));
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
    const v = document.querySelector("video");
    const playBtn = document.getElementById("pear-mini-play");
    const vol = document.getElementById("pear-mini-vol");
    if (v) {
      root.classList.toggle("is-paused", Boolean(v.paused));
      if (playBtn) {
        const nextMode = v.paused ? "play" : "pause";
        if (playBtn.getAttribute("data-state") !== nextMode) {
          playBtn.setAttribute("data-state", nextMode);
          clearChildren(playBtn);
          playBtn.appendChild(
            v.paused
              ? makeSvg(["M6 4l14 8-14 8V4z"], "pear-pill-ico pear-ico-pop")
              : makeSvg(["M6 4h4v16H6z", "M14 4h4v16h-4z"], "pear-pill-ico pear-ico-pop")
          );
        }
      }
      if (vol) {
        const plugins = getPlugins();
        const lin = (plugins && typeof plugins.invertVolumeCurve === "function")
          ? plugins.invertVolumeCurve(v.volume || 0)
          : (v.volume || 0);
        vol.value = String(Math.round(Math.max(0, Math.min(1, lin)) * 100));
      }
      const seekEl = document.getElementById("pear-mini-seek");
      const curEl = document.getElementById("pear-mini-cur");
      const durEl = document.getElementById("pear-mini-dur");
      if (!(seekEl && seekEl.dataset.dragging === "1")) {
        if (seekEl && Number.isFinite(v.duration) && v.duration > 0) {
          seekEl.value = String(Math.round(((v.currentTime || 0) / v.duration) * 100));
          if (curEl) curEl.textContent = formatTime(v.currentTime || 0);
          if (durEl) durEl.textContent = formatTime(v.duration);
        } else {
          if (seekEl) seekEl.value = "0";
          if (curEl) curEl.textContent = "00:00";
          if (durEl) durEl.textContent = "00:00";
        }
      }
    }
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && document.documentElement && document.documentElement.classList.contains("pear-mini-player")) {
      e.stopImmediatePropagation();
      sendIpc({ type: "setMiniPlayer", enabled: false });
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
    const liveId = (window.__PEAR_CONTROL__ && typeof window.__PEAR_CONTROL__.getVideoId === "function")
      ? window.__PEAR_CONTROL__.getVideoId()
      : "";
    const vid = (rt && rt.currentVideoId) || liveId;
    if (!vid || (liveId && liveId !== vid) || resumePromptedForId === vid) return;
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
          L(`Продолжено с ${formatTime(pos)}`, `Resumed at ${formatTime(pos)}`),
          L("Сначала", "Start over"),
          () => {
            const vNow = document.querySelector("video");
            if (vNow) vNow.currentTime = 0;
          },
          4500
        );
      }
    } else if (ctrl && typeof ctrl.showActionToast === "function") {
      ctrl.showActionToast(
        L(`Сохранена позиция: ${formatTime(pos)}`, `Saved position: ${formatTime(pos)}`),
        L("Продолжить", "Resume"),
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
  let lastAppliedProfileSig = "";
  let pendingProfileVolume = null;

  function applyAudioProfileForActiveDevice(force) {
    if (!isEnabled("audio-profiles")) {
      lastAppliedProfileSig = "";
      pendingProfileVolume = null;
      return;
    }
    const cfg = pCfg("audio-profiles");
    const profiles = cfg.profiles && typeof cfg.profiles === "object" ? cfg.profiles : {};
    const sinkId = isEnabled("custom-output-device") ? (pCfg("custom-output-device").sinkId || "default") : "default";
    const prof = profiles[sinkId];
    if (!prof) {
      lastAppliedProfileSig = "";
      pendingProfileVolume = null;
      return;
    }
    const sig = `${sinkId}:${JSON.stringify(prof)}`;
    if (!force && lastAppliedProfileSig === sig) return;
    lastAppliedProfileSig = sig;

    const ctrl = getCtrl();
    const plugins = getPlugins();
    const presets = window.__PEAR_EQ_PRESETS__ || {};
    const bands = Array.isArray(prof.bands) ? prof.bands : (presets[prof.preset] || null);

    if (bands && plugins && typeof plugins.setEqualizerLive === "function") {
      const hasPreamp = typeof prof.preampDb === "number" && Number.isFinite(prof.preampDb);
      const eqPatch = { enabled: true, bands, preset: prof.preset || "" };
      if (hasPreamp) eqPatch.preampDb = prof.preampDb;
      plugins.setEqualizerLive(bands, hasPreamp ? prof.preampDb : undefined);
      sendIpc({
        type: "updatePluginConfig",
        plugin_id: "equalizer",
        patch: eqPatch,
      });
    }
    if (typeof prof.volume === "number" && Number.isFinite(prof.volume) && ctrl) {
      const clampedVol = Math.max(0, Math.min(100, prof.volume));
      if (document.querySelector("video")) {
        pendingProfileVolume = null;
        ctrl.setVolume(clampedVol);
      } else {
        pendingProfileVolume = clampedVol;
      }
    }
    if (ctrl) ctrl.showToast(L(`Применён профиль: ${prof.label || prof.preset || "Устройство"}`, `Audio profile applied: ${prof.label || prof.preset || "Device"}`), 2000);
  }

  // =========================================================================
  // 5. Command Palette (Ctrl+K)
  // =========================================================================
  const paletteState = {
    overlay: null,
    selectedIdx: 0,
    filtered: [],
    lastFocused: null,
  };

  const EQ_PRESET_LABELS_RU = {
    Flat: "Ровно",
    "Bass Boost": "Больше баса",
    Vocal: "Вокал",
    Rock: "Рок",
    Electronic: "Электроника",
    "Late Night": "Ночной режим",
  };

  function catLabel(cat) {
    switch (cat) {
      case "core-ui": return L("Интерфейс", "Core & UI");
      case "audio-playback": return L("Звук", "Audio");
      case "integrations": return L("Интеграции", "Integrations");
      case "privacy-performance": return L("Приватность", "Privacy");
      default: return cat || "";
    }
  }

  function buildPaletteCommands() {
    const ctrl = getCtrl();
    const rt = getRuntime();
    const cmds = [
      { label: L("Плеер: Пауза / Воспроизведение", "Playback: Play / Pause"), hint: L("Действие", "Action"), searchKey: "play pause toggle", run: () => ctrl && ctrl.togglePlay() },
      { label: L("Плеер: Следующий трек", "Playback: Next Track"), hint: L("Действие", "Action"), searchKey: "next skip", run: () => ctrl && ctrl.next() },
      { label: L("Плеер: Предыдущий трек", "Playback: Previous Track"), hint: L("Действие", "Action"), searchKey: "previous prev", run: () => ctrl && ctrl.previous() },
      { label: L("Плеер: Лайк текущему треку", "Playback: Like Current Track"), hint: L("Действие", "Action"), searchKey: "like thumb", run: () => ctrl && ctrl.like() },
      { label: L("Плеер: Перемешать", "Playback: Shuffle"), hint: L("Действие", "Action"), searchKey: "shuffle", run: () => ctrl && ctrl.shuffle() },
      { label: L("Открыть настройки RipePear", "Open RipePear Settings"), hint: "Ctrl+,", searchKey: "settings options", run: () => ctrl && ctrl.openSettings() },
    ];

    if (isEnabled("mini-player")) {
      cmds.push({
        label: L("Мини-плеер: переключить компактный режим", "Mini Player: Toggle Compact Mode"),
        hint: L("Окно", "Window"),
        searchKey: "mini player compact",
        run: () => {
          const st = ctrl && ctrl.getState ? ctrl.getState() : null;
          const cur = Boolean(st && st.runtimeStatus && st.runtimeStatus.miniPlayerActive);
          sendIpc({ type: "setMiniPlayer", enabled: !cur });
        },
      });
    }
    if (isEnabled("sleep-timer")) {
      cmds.push(
        { label: L("Таймер сна: 15 минут", "Sleep Timer: 15 minutes"), hint: L("Таймер", "Timer"), searchKey: "sleep timer 15", run: () => startSleepCountdown(15) },
        { label: L("Таймер сна: 30 минут", "Sleep Timer: 30 minutes"), hint: L("Таймер", "Timer"), searchKey: "sleep timer 30", run: () => startSleepCountdown(30) },
        { label: L("Таймер сна: до конца трека", "Sleep Timer: End of track"), hint: L("Таймер", "Timer"), searchKey: "sleep timer end", run: () => startSleepEndOfTrack() },
        { label: L("Таймер сна: отменить", "Sleep Timer: Cancel"), hint: L("Таймер", "Timer"), searchKey: "sleep timer cancel", run: () => stopSleepTimer(true) }
      );
    }

    const presets = window.__PEAR_EQ_PRESETS__ || {};
    for (const [name, bands] of Object.entries(presets)) {
      const disp = isRu() ? (EQ_PRESET_LABELS_RU[name] || name) : name;
      cmds.push({
        label: L(`Пресет эквалайзера: ${disp}`, `Equalizer Preset: ${disp}`),
        hint: "EQ",
        searchKey: `eq equalizer preset ${name}`,
        run: () => {
          sendIpc({
            type: "updatePluginConfig",
            plugin_id: "equalizer",
            patch: { enabled: true, preset: name, bands },
          });
          if (ctrl) ctrl.showToast(L(`Пресет EQ: ${disp}`, `EQ Preset: ${disp}`), 1800);
        },
      });
    }

    const st = ctrl && ctrl.getState ? ctrl.getState() : null;
    const catalog = (st && st.bootstrap && st.bootstrap.catalog) || [];
    for (const p of catalog) {
      const enabled = Boolean(rt && rt.config && rt.config.plugins && rt.config.plugins[p.id] && rt.config.plugins[p.id].enabled);
      cmds.push({
        label: `${enabled ? L("Выключить", "Disable") : L("Включить", "Enable")}: ${p.name}`,
        hint: catLabel(p.category),
        searchKey: `${p.id || ""} ${p.nameEn || ""} ${p.category || ""}`,
        run: () => {
          sendIpc({ type: "setPluginEnabled", plugin_id: p.id, enabled: !enabled });
          if (ctrl) ctrl.showToast(`${p.name}: ${!enabled ? L("вкл", "enabled") : L("выкл", "disabled")}`, 1800);
        },
      });
    }
    return cmds;
  }

  function closeCommandPalette() {
    if (paletteState.overlay && !paletteState.overlay.classList.contains("hidden")) {
      paletteState.overlay.classList.add("hidden");
      if (paletteState.lastFocused && typeof paletteState.lastFocused.focus === "function" && paletteState.lastFocused.isConnected) {
        try { paletteState.lastFocused.focus({ preventScroll: true }); } catch (_) {}
      }
      paletteState.lastFocused = null;
    }
  }

  function renderPaletteList(listEl, query) {
    const prevScrollTop = listEl.scrollTop;
    clearChildren(listEl);
    const q = (query || "").trim().toLowerCase();
    const all = buildPaletteCommands();
    paletteState.filtered = all.filter((c) => {
      if (!q) return true;
      return c.label.toLowerCase().includes(q)
        || c.hint.toLowerCase().includes(q)
        || (c.searchKey && c.searchKey.toLowerCase().includes(q));
    }).slice(0, 30);
    if (paletteState.selectedIdx >= paletteState.filtered.length) {
      paletteState.selectedIdx = Math.max(0, paletteState.filtered.length - 1);
    }
    if (!paletteState.filtered.length) {
      listEl.appendChild(el("div", "pear-cmd-empty", L("Ничего не найдено", "No matching commands")));
      return;
    }
    let selectedEl = null;
    paletteState.filtered.forEach((cmd, idx) => {
      const isSelected = idx === paletteState.selectedIdx;
      const item = el("button", "pear-cmd-item" + (isSelected ? " selected" : ""));
      item.type = "button";
      item.appendChild(el("span", "", cmd.label));
      item.appendChild(el("span", "pear-meta-tag", cmd.hint));
      item.addEventListener("click", () => {
        closeCommandPalette();
        cmd.run();
      });
      listEl.appendChild(item);
      if (isSelected) selectedEl = item;
    });
    listEl.scrollTop = prevScrollTop;
    if (selectedEl && typeof selectedEl.scrollIntoView === "function") {
      selectedEl.scrollIntoView({ block: "nearest" });
    }
  }

  function openCommandPalette() {
    if (!document.body) return;
    if (!paletteState.overlay) {
      const overlay = el("div", "pear-cmd-overlay hidden");
      overlay.id = "pear-cmd-palette";
      overlay.addEventListener("click", (e) => {
        if (e.target === overlay) closeCommandPalette();
      });
      overlay.addEventListener("wheel", (e) => {
        e.stopPropagation();
        let node = e.target && e.target.nodeType === 3 ? e.target.parentElement : e.target;
        let canScroll = false;
        while (node && node !== overlay) {
          if (node.nodeType === 1) {
            const cs = getComputedStyle(node);
            if (
              e.deltaY !== 0 &&
              (cs.overflowY === "auto" || cs.overflowY === "scroll" || cs.overflowY === "overlay") &&
              node.scrollHeight > node.clientHeight + 1 &&
              ((e.deltaY < 0 && node.scrollTop > 0) ||
                (e.deltaY > 0 && node.scrollTop + node.clientHeight < node.scrollHeight - 1))
            ) {
              canScroll = true;
              break;
            }
          }
          node = node.parentElement;
        }
        if (!canScroll) {
          e.preventDefault();
        }
      }, { passive: false });
      const box = el("div", "pear-cmd-box");
      box.setAttribute("role", "dialog");
      box.setAttribute("aria-modal", "true");
      box.setAttribute("aria-label", L("Палитра команд", "Command Palette"));
      const input = el("input", "pear-input pear-cmd-input");
      input.placeholder = L("Введите команду, пресет или плагин...", "Type a command, preset, or plugin...");
      input.setAttribute("aria-label", L("Поиск команд", "Command palette search"));
      const list = el("div", "pear-cmd-list");

      input.addEventListener("input", () => {
        paletteState.selectedIdx = 0;
        renderPaletteList(list, input.value);
      });
      box.addEventListener("keydown", (e) => {
        e.stopPropagation();
        if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && (e.code === "KeyK" || (e.key || "").toLowerCase() === "k")) {
          e.preventDefault();
          closeCommandPalette();
          return;
        }
        if (e.key === "Tab") {
          const focusables = Array.from(box.querySelectorAll("input, button:not([disabled])")).filter((n) => n.offsetParent !== null);
          if (focusables.length) {
            const first = focusables[0];
            const last = focusables[focusables.length - 1];
            if (e.shiftKey && document.activeElement === first) {
              e.preventDefault();
              last.focus();
            } else if (!e.shiftKey && document.activeElement === last) {
              e.preventDefault();
              first.focus();
            }
          }
          return;
        }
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
    closePopover();
    if (window.__PEAR_SETTINGS__ && typeof window.__PEAR_SETTINGS__.close === "function") {
      const settingsOverlay = document.getElementById("pear-settings-overlay");
      if (settingsOverlay && !settingsOverlay.classList.contains("hidden")) {
        window.__PEAR_SETTINGS__.close();
      }
    }
    paletteState.lastFocused = document.activeElement;
    const boxEl = paletteState.overlay.querySelector(".pear-cmd-box");
    if (boxEl) boxEl.setAttribute("aria-label", L("Палитра команд", "Command Palette"));
    const input = paletteState.overlay.querySelector(".pear-cmd-input");
    const list = paletteState.overlay.querySelector(".pear-cmd-list");
    paletteState.selectedIdx = 0;
    if (input) {
      input.value = "";
      input.placeholder = L("Введите команду, пресет или плагин...", "Type a command, preset, or plugin...");
      input.setAttribute("aria-label", L("Поиск команд", "Command palette search"));
    }
    if (list) renderPaletteList(list, "");
    paletteState.overlay.classList.remove("hidden");
    if (input) input.focus();
  }

  window.__PEAR_COMMAND_PALETTE__ = { open: openCommandPalette, close: closeCommandPalette };

  document.addEventListener("keydown", (e) => {
    if (!isEnabled("command-palette")) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && (e.code === "KeyK" || (e.key || "").toLowerCase() === "k")) {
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
      const keys = Object.keys(map || {});
      const trimmed = keys.length > 50
        ? Object.fromEntries(keys.slice(-50).map((k) => [k, map[k]]))
        : map;
      localStorage.setItem(BOOKMARKS_KEY, JSON.stringify(trimmed));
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
    if (!isEnabled("loudness-normalization")) return;
    const rt = getRuntime();
    if (rt && (rt.fadingOutActive || rt.crossfadeTimer || rt.pendingFadeIn)) return;
    const now = performance.now();
    if (now - lastNormTickMs < 250) return;
    lastNormTickMs = now;

    const plugins = getPlugins();
    const nodes = plugins && typeof plugins.getAudioNodes === "function" ? plugins.getAudioNodes() : null;
    const tap = nodes && (nodes.normAnalyserNode || nodes.analyserNode);
    if (!nodes || !tap || !nodes.normGainNode || !nodes.audioCtx) return;

    if (!normBuf || normBuf.length !== tap.fftSize) {
      normBuf = new Uint8Array(tap.fftSize);
    }
    tap.getByteTimeDomainData(normBuf);
    let sumSq = 0;
    for (let i = 0; i < normBuf.length; i++) {
      const s = (normBuf[i] - 128) / 128;
      sumSq += s * s;
    }
    const vEl = document.querySelector("video");
    if (vEl && (vEl.muted || vEl.volume < 0.05)) return;
    const rawRms = Math.sqrt(sumSq / normBuf.length);
    const rms = vEl ? rawRms / vEl.volume : rawRms;
    if (rms < 0.005) return; // Silence, do not pump noise floor

    const currentDb = 20 * Math.log10(rms);
    normEmaDb = normEmaDb * 0.85 + currentDb * 0.15;

    const cfg = pCfg("loudness-normalization");
    const targetDb = Number.isFinite(Number(cfg.targetLufs)) ? Number(cfg.targetLufs) : -14;
    const rawMaxBoost = Number(cfg.maxBoostDb);
    const maxBoostDb = Math.max(0, Math.min(12, Number.isFinite(rawMaxBoost) ? rawMaxBoost : 6));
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
    return `${host}/watch?v=${encodeURIComponent(videoId || "")}${tPart}`;
  }

  function copyCurrentTrackText() {
    const ctrl = getCtrl();
    const st = ctrl && ctrl.getState ? ctrl.getState() : null;
    const song = st && st.currentSong;
    if (!song || !ctrl) return;
    const tpl = String(pCfg("quick-track-actions").copyTemplate || "{artist} - {title}");
    const artistVal = song.artist || "Unknown Artist";
    const titleVal = song.title || "Unknown Title";
    const albumVal = song.album || "";
    const text = tpl
      .replace(/\{artist\}/g, () => artistVal)
      .replace(/\{title\}/g, () => titleVal)
      .replace(/\{album\}/g, () => albumVal);
    ctrl.copyText(text);
    ctrl.showToast(L("Скопировано: ", "Copied: ") + text, 2000);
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
    if (paper && (paper.style.display === "none" || paper.getAttribute("aria-hidden") === "true" || getComputedStyle(paper).display === "none")) {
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
        if (ctrl) ctrl.showToast(L("Воспроизведение подтверждено", "Auto-confirmed playback"), 1800);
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

  let playlistShelfObs = null;
  let playlistObservedContents = null;
  let playlistLastUrl = "";

  function disconnectPlaylistObserver() {
    if (playlistShelfObs) {
      playlistShelfObs.disconnect();
      playlistShelfObs = null;
      playlistObservedContents = null;
    }
  }

  function syncPlaylistSearchBar() {
    const existing = document.getElementById("pear-playlist-search-bar");
    if (!isEnabled("playlist-search")) {
      disconnectPlaylistObserver();
      playlistLastUrl = "";
      if (existing) {
        const shelf = existing.parentElement;
        if (shelf) applyPlaylistFilter(shelf, "");
        existing.remove();
      }
      return;
    }
    const shelves = document.querySelectorAll("ytmusic-playlist-shelf-renderer");
    let shelf = null;
    for (let i = 0; i < shelves.length; i++) {
      const s = shelves[i];
      if (!s.hidden && getComputedStyle(s).display !== "none") {
        shelf = s;
        break;
      }
    }
    if (!shelf) {
      disconnectPlaylistObserver();
      if (existing) {
        if (existing.parentElement) applyPlaylistFilter(existing.parentElement, "");
        existing.remove();
      }
      return;
    }
    const curUrl = location.href;
    const urlChanged = Boolean(playlistLastUrl && curUrl !== playlistLastUrl);
    playlistLastUrl = curUrl;

    const contents = shelf.querySelector("#contents") || shelf;
    if (playlistObservedContents !== contents) {
      disconnectPlaylistObserver();
      playlistObservedContents = contents;
      playlistShelfObs = new MutationObserver(() => {
        const inp = document.querySelector("#pear-playlist-search-bar input");
        applyPlaylistFilter(shelf, inp ? inp.value : "");
      });
      playlistShelfObs.observe(contents, { childList: true });
    }

    if (existing && existing.parentElement === shelf) {
      const existingInput = existing.querySelector("input");
      const existingClear = existing.querySelector("button");
      if (existingInput) {
        existingInput.placeholder = L("Фильтр треков в плейлисте...", "Filter tracks in playlist...");
        existingInput.setAttribute("aria-label", existingInput.placeholder);
        if (urlChanged) existingInput.value = "";
      }
      if (existingClear) existingClear.textContent = L("Сброс", "Clear");
      applyPlaylistFilter(shelf, existingInput ? existingInput.value : "");
      return;
    }
    if (existing) {
      if (existing.parentElement) applyPlaylistFilter(existing.parentElement, "");
      existing.remove();
    }

    const bar = el("div", "pear-playlist-search-bar");
    bar.id = "pear-playlist-search-bar";
    const input = el("input", "pear-input");
    input.placeholder = L("Фильтр треков в плейлисте...", "Filter tracks in playlist...");
    input.setAttribute("aria-label", input.placeholder);
    const countEl = el("span", "pear-meta-tag");
    countEl.id = "pear-playlist-search-count";
    const clearBtn = el("button", "pear-btn", L("Сброс", "Clear"));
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
      const stMode = sleepState.mode === "off" ? "st0" : (sleepState.mode === "countdown" ? "st1" : "stx");
      const abActive = abState.a !== null && abState.b !== null && abState.b - abState.a >= 0.2;
      return [
        isEnabled("sleep-timer") ? stMode : "st0",
        isEnabled("mini-player") ? "mp1" : "mp0",
        isEnabled("ab-loop") ? `ab:${abActive ? 1 : 0}:${abState.a ?? ""}-${abState.b ?? ""}` : "ab0",
        isEnabled("quick-track-actions") ? "qta1" : "qta0",
      ].join("|");
    },
    onPlayerBarPills(wrap) {
      const ctrl = getCtrl();
      if (isEnabled("sleep-timer")) {
        const stBtn = el("button", "pear-pill-btn" + (sleepState.mode !== "off" ? " is-active" : ""));
        stBtn.id = "pear-sleep-pill";
        stBtn.type = "button";
        stBtn.title = L("Таймер сна", "Sleep Timer");
        stBtn.appendChild(makeSvg(["M12 22a9 9 0 1 0 0-18 9 9 0 0 0 0 18z", "M12 7v5l3 2"], "pear-pill-ico"));
        const stLbl = el("span", "pear-sleep-lbl pear-pill-lbl", sleepState.lastPillText || sleepDefaultLabel());
        stBtn.appendChild(stLbl);
        const stFill = el("span", "pear-timer-fill");
        stBtn.appendChild(stFill);
        const remRatio = sleepState.mode === "countdown" && sleepState.totalMs > 0
          ? Math.max(0, Math.min(1, (sleepState.endAtMs - Date.now()) / sleepState.totalMs))
          : (sleepState.mode === "end-of-track" ? 1 : 0);
        stBtn.style.setProperty("--pear-timer-progress", String(remRatio));
        stBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          togglePopover("sleep-timer", stBtn, (pop) => {
            pop.appendChild(el("div", "pear-popover-title", L("Таймер сна", "Sleep Timer")));
            const grid = el("div", "pear-popover-row");
            for (const m of [15, 30, 45, 60]) {
              const b = el("button", "pear-btn", L(`${m} мин`, `${m}m`));
              b.type = "button";
              b.addEventListener("click", () => {
                startSleepCountdown(m);
                closePopover();
              });
              grid.appendChild(b);
            }
            pop.appendChild(grid);
            const endBtn = el("button", "pear-btn", L("В конце текущего трека", "End of current track"));
            endBtn.type = "button";
            endBtn.addEventListener("click", () => {
              startSleepEndOfTrack();
              closePopover();
            });
            pop.appendChild(endBtn);
            if (sleepState.mode !== "off") {
              const cancelBtn = el("button", "pear-btn", L("Отменить таймер", "Cancel timer"));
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
        const abActive = abState.a !== null && abState.b !== null && abState.b - abState.a >= 0.2;
        const abBtn = el("button", "pear-pill-btn" + (abActive ? " is-active" : ""), abActive ? "A-B*" : "A-B");
        abBtn.type = "button";
        abBtn.title = L("Повтор фрагмента A-B и закладки", "A-B Loop & Bookmarks");
        abBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          togglePopover("ab-loop", abBtn, (pop) => {
            pop.appendChild(el("div", "pear-popover-title", L("Повтор A-B и закладки", "A-B Loop & Bookmarks")));
            const row = el("div", "pear-popover-row");
            const getNow = () => {
              const vNow = document.querySelector("video");
              return vNow && Number.isFinite(vNow.currentTime) ? vNow.currentTime : 0;
            };
            const cur = getNow();
            const refreshPillsNow = () => {
              const plugins = getPlugins();
              if (plugins && typeof plugins.refreshPills === "function") plugins.refreshPills();
            };

            const setA = el("button", "pear-btn", abState.a !== null ? `A: ${formatTime(abState.a)}` : L("Точка A", "Set A"));
            setA.type = "button";
            setA.addEventListener("click", () => {
              abState.a = getNow();
              if (abState.b !== null && abState.b - abState.a < 0.2) abState.b = null;
              renderAbProgressMarker();
              refreshPillsNow();
              closePopover();
            });

            const setB = el("button", "pear-btn", abState.b !== null ? `B: ${formatTime(abState.b)}` : L("Точка B", "Set B"));
            setB.type = "button";
            setB.addEventListener("click", () => {
              const nowT = getNow();
              if (abState.a === null) abState.a = 0;
              if (Math.abs(nowT - abState.a) < 0.2) {
                if (ctrl) ctrl.showToast(L("Точки A и B слишком близко", "A and B points are too close"), 1800);
                closePopover();
                return;
              }
              if (nowT < abState.a) {
                abState.b = abState.a;
                abState.a = nowT;
              } else {
                abState.b = nowT;
              }
              renderAbProgressMarker();
              refreshPillsNow();
              closePopover();
            });

            const clr = el("button", "pear-btn", L("Сброс", "Clear"));
            clr.type = "button";
            clr.addEventListener("click", () => {
              abState.a = null;
              abState.b = null;
              renderAbProgressMarker();
              refreshPillsNow();
              closePopover();
            });

            row.appendChild(setA);
            row.appendChild(setB);
            row.appendChild(clr);
            pop.appendChild(row);

            const rt = getRuntime();
            const vid = (rt && rt.currentVideoId) || "";
            const addBm = el("button", "pear-btn", L(`Закладка (${formatTime(cur)})`, `+ Bookmark (${formatTime(cur)})`));
            addBm.type = "button";
            addBm.addEventListener("click", () => {
              if (!vid) return;
              const nowT = getNow();
              const map = loadBookmarks();
              const list = Array.isArray(map[vid]) ? map[vid] : [];
              list.push({ pos: Math.floor(nowT), label: formatTime(nowT) });
              map[vid] = list.slice(-20);
              saveBookmarks(map);
              closePopover();
              if (ctrl) ctrl.showToast(L(`Закладка: ${formatTime(nowT)}`, `Bookmark saved at ${formatTime(nowT)}`), 1800);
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
                del.setAttribute("aria-label", L("Удалить закладку", "Delete bookmark"));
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
        const qtaBtn = el("button", "pear-pill-btn");
        qtaBtn.type = "button";
        qtaBtn.setAttribute("aria-label", L("Быстрые действия с треком", "Quick Track Actions"));
        qtaBtn.title = qtaBtn.getAttribute("aria-label");
        const dotsSvg = document.createElementNS(SVG_NS, "svg");
        dotsSvg.setAttribute("viewBox", "0 0 24 24");
        dotsSvg.setAttribute("fill", "currentColor");
        dotsSvg.setAttribute("aria-hidden", "true");
        dotsSvg.setAttribute("class", "pear-pill-ico pear-pill-ico--more");
        for (const cx of [5, 12, 19]) {
          const c = document.createElementNS(SVG_NS, "circle");
          c.setAttribute("cx", String(cx));
          c.setAttribute("cy", "12");
          c.setAttribute("r", "2");
          dotsSvg.appendChild(c);
        }
        qtaBtn.appendChild(dotsSvg);
        qtaBtn.addEventListener("click", (e) => {
          e.stopPropagation();
          togglePopover("quick-track-actions", qtaBtn, (pop) => {
            pop.appendChild(el("div", "pear-popover-title", L("Быстрые действия", "Quick Track Actions")));
            const st = ctrl && ctrl.getState ? ctrl.getState() : null;
            const song = st && st.currentSong;
            const rt = getRuntime();
            const actions = [
              [L("Копировать Исполнитель - Название", "Copy Artist - Title"), () => copyCurrentTrackText()],
              [
                L("Копировать ссылку на трек", "Copy Track URL"),
                () => {
                  if (song && song.videoId && ctrl) {
                    const url = buildTrackUrl(song.videoId);
                    ctrl.copyText(url);
                    ctrl.showToast(L("Ссылка скопирована", "Copied track URL"), 1800);
                  }
                },
              ],
              [
                L("Копировать ссылку с таймкодом", "Copy URL at Current Time"),
                () => {
                  const v = document.querySelector("video");
                  const t = v ? Math.floor(v.currentTime || 0) : 0;
                  if (song && song.videoId && ctrl) {
                    const url = buildTrackUrl(song.videoId, t);
                    ctrl.copyText(url);
                    ctrl.showToast(L(`Скопировано с ${formatTime(t)}`, `Copied URL at ${formatTime(t)}`), 1800);
                  }
                },
              ],
              [
                L("Открыть в браузере", "Open in Browser"),
                () => {
                  if (song && song.videoId) {
                    sendIpc({ type: "openExternal", url: `https://music.youtube.com/watch?v=${encodeURIComponent(song.videoId)}` });
                  } else if (ctrl) {
                    ctrl.showToast(L("Нет активного трека", "No active track"), 1800);
                  }
                },
              ],
              [
                L("Открыть обложку", "Open Cover Art"),
                () => {
                  if (song && song.imageSrc) {
                    sendIpc({ type: "openExternal", url: song.imageSrc });
                  } else if (ctrl) {
                    ctrl.showToast(L("Обложка недоступна", "No cover art available"), 1800);
                  }
                },
              ],
              [
                L("Копировать текст песни", "Copy Lyrics"),
                () => {
                  if (!ctrl) return;
                  const lyr = rt && rt.lyricsData;
                  const txt = lyr
                    ? (lyr.synced && Array.isArray(lyr.lines)
                      ? lyr.lines.map((l) => l.text).join("\n")
                      : (lyr.plainLyrics || ""))
                    : "";
                  if (txt) {
                    ctrl.copyText(txt);
                    ctrl.showToast(L("Текст скопирован", "Copied lyrics"), 1800);
                  } else {
                    ctrl.showToast(L("Текст для трека не загружен", "No lyrics loaded for this track"), 2000);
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
        const mpBtn = el("button", "pear-pill-btn");
        mpBtn.type = "button";
        mpBtn.title = L("Переключить в мини-плеер", "Switch to Mini Player");
        mpBtn.appendChild(makeSvg(["M3 3h18v18H3z", "M11 11h7v7h-7z"], "pear-pill-ico"));
        mpBtn.appendChild(el("span", "pear-pill-lbl", L("Мини", "Mini")));
        mpBtn.addEventListener("click", () => {
          sendIpc({ type: "setMiniPlayer", enabled: true });
        });
        wrap.appendChild(mpBtn);
      }
    },
    checkAutoConfirmDialog,
    onConfig() {
      if (activePopoverOwner && !isEnabled(activePopoverOwner)) {
        closePopover();
      }
      if (!isEnabled("command-palette")) {
        closeCommandPalette();
      }
      if (!isEnabled("sleep-timer") && sleepState.mode !== "off") {
        stopSleepTimer(true);
      }
      if (!isEnabled("ab-loop")) {
        abState.a = null;
        abState.b = null;
        renderAbProgressMarker();
      }
      if (!isEnabled("loudness-normalization")) {
        normEmaDb = -16;
        normBuf = null;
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
      if (pendingProfileVolume !== null && getCtrl()) {
        const volToApply = pendingProfileVolume;
        pendingProfileVolume = null;
        getCtrl().setVolume(volToApply);
      }
      tryResumePosition(video);
      renderAbProgressMarker();
    },
    onVolumeChanged(linearVol) {
      const vol = document.getElementById("pear-mini-vol");
      if (vol && Number.isFinite(linearVol)) {
        vol.value = String(Math.round(Math.max(0, Math.min(1, linearVol)) * 100));
      }
    },
    onSongChanged(song) {
      const vid = (song && song.videoId) || "";
      if (sleepState.mode === "end-of-track") {
        stopSleepTimer(false);
        if (isEnabled("sleep-timer")) {
          const v = document.querySelector("video");
          if (v) v.pause();
          const ctrl = getCtrl();
          if (ctrl) ctrl.showToast(L("Таймер сна: пауза в конце трека", "Sleep timer: paused at track end"), 3000);
        }
      }
      if (abState.videoId !== vid && pCfg("ab-loop").clearOnTrackChange !== false) {
        abState.videoId = vid;
        abState.a = null;
        abState.b = null;
      }
      resumePromptedForId = "";
      tryResumePosition(document.querySelector("video"));
      normEmaDb = -16;
      const plugins = getPlugins();
      const nodes = plugins && typeof plugins.getAudioNodes === "function" ? plugins.getAudioNodes() : null;
      if (nodes && nodes.normGainNode && nodes.audioCtx) {
        nodes.normGainNode.gain.setTargetAtTime(1.0, nodes.audioCtx.currentTime, 0.05);
      }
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
            if (elapsed >= video.duration - 15) {
              delete map[vid];
              saveResumeMap(map);
            } else if (elapsed >= 10) {
              map[vid] = { pos: Math.floor(elapsed), ts: now };
              saveResumeMap(map);
            }
          }
        }
      }
      updateLoudnessNormalization();
      const ctrl = getCtrl();
      const st = ctrl && ctrl.getState ? ctrl.getState() : null;
      if (st && st.runtimeStatus && st.runtimeStatus.miniPlayerActive) {
        const miniSeek = document.getElementById("pear-mini-seek");
        const miniCur = document.getElementById("pear-mini-cur");
        const miniDur = document.getElementById("pear-mini-dur");
        if (miniSeek && miniSeek.dataset.dragging !== "1" && video && Number.isFinite(video.duration) && video.duration > 0) {
          miniSeek.value = String(Math.round((elapsed / video.duration) * 100));
          if (miniCur) miniCur.textContent = formatTime(elapsed);
          if (miniDur) miniDur.textContent = formatTime(video.duration);
        }
      }
    },
    onPlaybackChanged() {
      renderMiniPlayerOverlay();
    },
    onMiniPlayerChanged() {
      closePopover();
      renderMiniPlayerOverlay();
    },
    onPipModeChanged() {
      closePopover();
    },
  });
})();
