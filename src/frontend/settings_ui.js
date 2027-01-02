// RipePear - Trusted-Types-Safe In-App Settings Modal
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
    lastFocused: null,
    lastDarkThemeId: null,
    lastLang: null,
    eqTimer: null,
    eqFlushFn: null,
    histTimer: null,
    histQuery: "",
    docKeyHandlerBound: false,
  };

  function sendIpc(payload) {
    if (typeof __pearInternalPostIpc === "function") {
      __pearInternalPostIpc(payload);
    }
  }

  function isRu() {
    return Boolean(state.bootstrap && state.bootstrap.lang === "ru");
  }

  function L(ru, en) {
    return isRu() ? ru : en;
  }

  function deepMerge(target, patch) {
    if (!patch || typeof patch !== "object" || Array.isArray(patch)) return patch;
    const dst = target && typeof target === "object" && !Array.isArray(target) ? target : {};
    for (const key of Object.keys(patch)) {
      if (key === "__proto__" || key === "constructor" || key === "prototype") continue;
      const val = patch[key];
      if (val === null) {
        delete dst[key];
      } else if (val && typeof val === "object" && !Array.isArray(val)) {
        dst[key] = deepMerge(dst[key], val);
      } else {
        dst[key] = val;
      }
    }
    return dst;
  }

  function svgEl(tag, attrs) {
    const node = document.createElementNS(SVG_NS, tag);
    if (attrs) {
      for (const [k, v] of Object.entries(attrs)) {
        node.setAttribute(k, String(v));
      }
    }
    return node;
  }

  function createBrandLogoSvg(className) {
    const pfx = "pear-brand-";
    const svg = svgEl("svg", { viewBox: "0 0 256 256", "aria-hidden": "true" });
    if (className) svg.setAttribute("class", className);

    const defs = svgEl("defs");
    const addLinGrad = (id, x1, y1, x2, y2, stops) => {
      const g = svgEl("linearGradient", { id: pfx + id, x1, y1, x2, y2 });
      for (const [off, col, op] of stops) {
        const s = svgEl("stop", { offset: off, "stop-color": col });
        if (op !== undefined) s.setAttribute("stop-opacity", String(op));
        g.appendChild(s);
      }
      defs.appendChild(g);
    };

    addLinGrad("bg", "0", "0", "1", "1", [
      ["0%", "#171B19"],
      ["100%", "#0D100F"],
    ]);
    addLinGrad("pear", "0", "0", "0", "1", [
      ["0%", "#D8F553"],
      ["100%", "#86D93B"],
    ]);
    svg.appendChild(defs);

    svg.appendChild(svgEl("rect", {
      x: 12, y: 12, width: 232, height: 232, rx: 58, ry: 58,
      fill: `url(#${pfx}bg)`,
    }));
    svg.appendChild(svgEl("path", {
      d: "M128 66 C147 66 159 80 160 100 C161 117 185 132 185 159 C185 191 160 216 128 216 C96 216 71 191 71 159 C71 132 95 117 96 100 C97 80 109 66 128 66 Z",
      fill: `url(#${pfx}pear)`,
    }));
    svg.appendChild(svgEl("path", {
      d: "M133 57 C134 37 150 25 170 28 C168 48 152 60 133 57 Z",
      fill: "#4ADE80",
    }));
    svg.appendChild(svgEl("path", {
      d: "M111 141.5 C111 136.6 116.4 133.6 120.6 136.1 L153.2 154.6 C157.4 157.0 157.4 163.0 153.2 165.4 L120.6 183.9 C116.4 186.4 111 183.4 111 178.5 Z",
      fill: "#111413",
    }));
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

  function createCheckSvg(className) {
    const svg = svgEl("svg", { viewBox: "0 0 14 14", "aria-hidden": "true" });
    if (className) svg.setAttribute("class", className);
    svg.appendChild(svgEl("path", { d: "M2.5 7.2L5.6 10.3L11.5 3.8" }));
    return svg;
  }

  const ICONS = {
    plugins: ["M12 2v4", "M8 6h8v4a4 4 0 0 1-8 0V6z", "M12 14v8", "M9 22h6"],
    options: ["M4 21v-7", "M4 10V3", "M12 21v-9", "M12 8V3", "M20 21v-5", "M20 12V3", "M1 14h6", "M9 8h6", "M17 16h6"],
    themes: ["M12 22a10 10 0 1 1 10-10c0 2.2-1.8 4-4 4h-2a2 2 0 0 0-2 2v2a2 2 0 0 1-2 2z", "M7.5 10.5h.01", "M12 7.5h.01", "M16.5 10.5h.01"],
    about: ["M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20z", "M12 16v-4", "M12 8h.01"],
    search: ["M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16z", "M21 21l-4.35-4.35"],
    close: ["M18 6L6 18", "M6 6l12 12"],
    chevron: ["M6 9l6 6 6-6"],
    moon: ["M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"],
    sun: ["M12 17a5 5 0 1 0 0-10 5 5 0 0 0 0 10z", "M12 1v2", "M12 21v2", "M4.22 4.22l1.42 1.42", "M18.36 18.36l1.42 1.42", "M1 12h2", "M21 12h2", "M4.22 19.78l1.42-1.42", "M18.36 5.64l1.42-1.42"],
  };

  function t(key, fallback) {
    const map = state.bootstrap && state.bootstrap.i18n;
    return (map && map[key]) || fallback;
  }

  function getRuntimeStatus() {
    const st = state.ctrl && state.ctrl.getState ? state.ctrl.getState() : null;
    return (st && st.runtimeStatus) || {};
  }

  // Interactive toggle switch with spring thumb & SVG stroke-dashoffset check (Marina Budarina)
  function createToggle(checked, onChange, ariaLabel) {
    const btn = el("button", "pear-toggle" + (checked ? " on" : ""));
    btn.type = "button";
    btn.setAttribute("role", "switch");
    btn.setAttribute("aria-checked", String(Boolean(checked)));
    if (ariaLabel) btn.setAttribute("aria-label", ariaLabel);
    const thumb = el("span", "pear-toggle-thumb");
    thumb.appendChild(createCheckSvg("pear-toggle-check"));
    btn.appendChild(thumb);
    btn.addEventListener("click", () => {
      const next = !btn.classList.contains("on");
      btn.classList.toggle("on", next);
      btn.setAttribute("aria-checked", String(next));
      onChange(next);
    });
    return btn;
  }

  // Interactive checkbox chip with animated SVG stroke-dashoffset draw (Marina Budarina)
  function createCheckChip(label, checked, onChange) {
    const lbl = el("label", "pear-check-chip");
    const cb = el("input");
    cb.type = "checkbox";
    cb.checked = Boolean(checked);
    cb.addEventListener("change", () => onChange(cb.checked));
    const box = el("span", "pear-check-box");
    box.appendChild(createCheckSvg(""));
    lbl.appendChild(cb);
    lbl.appendChild(box);
    lbl.appendChild(el("span", "", label));
    return lbl;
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
    const code = e.code || "";
    let keyName = "";
    if (/^Key[A-Z]$/.test(code)) keyName = code.slice(3);
    else if (/^Digit[0-9]$/.test(code)) keyName = code.slice(5);
    else if (/^F([1-9]|1[0-2])$/.test(code)) keyName = code;
    else if (code === "Space") keyName = "Space";
    else if (code === "ArrowLeft") keyName = "Left";
    else if (code === "ArrowRight") keyName = "Right";
    else if (code === "ArrowUp") keyName = "Up";
    else if (code === "ArrowDown") keyName = "Down";
    else {
      const rawKey = e.key || "";
      const lower = rawKey.toLowerCase();
      if (["control", "shift", "alt", "meta"].includes(lower)) return "";
      keyName = rawKey;
      if (lower === " ") keyName = "Space";
      else if (lower === "arrowleft") keyName = "Left";
      else if (lower === "arrowright") keyName = "Right";
      else if (lower === "arrowup") keyName = "Up";
      else if (lower === "arrowdown") keyName = "Down";
      else if (rawKey.length === 1) keyName = rawKey.toUpperCase();
    }
    if (!keyName) return "";
    parts.push(keyName);
    return parts.join("+");
  }

  function createKeyCaptureField(label, value, onSave) {
    const field = el("div", "pear-field");
    field.appendChild(el("span", "", label));
    const row = el("div", "pear-inline-row");
    const input = el("input", "pear-input pear-key-input");
    input.readOnly = true;
    input.placeholder = L("Нажмите клавиши...", "Press keys...");
    input.value = value || "";
    input.addEventListener("keydown", (e) => {
      if (e.key === "Tab") {
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        input.blur();
        return;
      }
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
    const clr = el("button", "pear-btn", L("Сброс", "Clear"));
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
        if (d.kind === "audiooutput" && d.deviceId !== "default") {
          const o = el("option", "", d.label || (L("Устройство ", "Device ") + d.deviceId.slice(0, 8)));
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
    "in-app-menu",
    "visualizer",
    "shortcuts",
    "api-server",
    "mcp-server",
    "equalizer",
    "audio-compressor",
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
    "auth-proxy-adapter",
    "tuna-obs",
    "lumiastream",
    "precise-volume",
  ]);

  const EQ_PRESET_LABELS_RU = {
    Flat: "Ровно",
    "Bass Boost": "Больше баса",
    Vocal: "Вокал",
    Rock: "Рок",
    Electronic: "Электроника",
    "Late Night": "Ночной режим",
  };

  function presetLabel(name) {
    return isRu() ? (EQ_PRESET_LABELS_RU[name] || name) : name;
  }

  function renderSubConfig(plugin, pCfg, patchFn) {
    if (!pCfg.enabled) return null;

    if (plugin.id === "in-app-menu") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", L("Позиция кнопки настроек", "Settings button position")));
      const sel = el("select", "pear-select");
      const choices = [
        ["auto", L("Авто (справа в панели, без наложения на поиск)", "Auto (right side, never overlaps search)")],
        ["left", L("Слева рядом с логотипом", "Left side next to logo")],
        ["floating", L("Плавающая кнопка в правом верхнем углу", "Floating button in top-right corner")],
      ];
      for (const [val, lbl] of choices) {
        const o = el("option", "", lbl);
        o.value = val;
        if ((pCfg.position || "auto") === val) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ position: sel.value }));
      field.appendChild(sel);
      box.appendChild(field);
      return box;
    }

    if (plugin.id === "visualizer") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", L("Стиль визуализатора", "Visualizer style")));
      const sel = el("select", "pear-select");
      const choices = [
        ["bars", L("Классические полосы вдоль нижней панели", "Classic bars along player bar")],
        ["fui-ring", L("Кольцевой FUI (Cockpit HUD, правый нижний угол)", "Circular FUI (Cockpit HUD, bottom-right)")],
      ];
      for (const [val, lbl] of choices) {
        const o = el("option", "", lbl);
        o.value = val;
        if ((pCfg.style || "bars") === val) o.selected = true;
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => patchFn({ style: sel.value }));
      field.appendChild(sel);
      box.appendChild(field);
      box.appendChild(el("div", "pear-card-desc", L(
        "AudioContext создаётся лениво и приостанавливается на паузе. Визуализатор останавливается, когда окно скрыто.",
        "AudioContext is created lazily and suspended on pause. The visualizer stops while the window is hidden."
      )));
      return box;
    }

    if (plugin.id === "audio-compressor") {
      const fuiStyle = Boolean(pCfg.fuiStyle);
      const box = el("div", "pear-subconfig" + (fuiStyle ? " pear-fui-rack" : ""));
      box.appendChild(createLabeledToggle(L("Стиль FUI Cockpit", "FUI Cockpit style"), fuiStyle, (v) => {
        patchFn({ fuiStyle: v });
        renderBody();
      }));
      const grid = el("div", "pear-form-grid");
      const thrVal = Number.isFinite(Number(pCfg.threshold)) ? Number(pCfg.threshold) : -24;
      const ratioVal = Number.isFinite(Number(pCfg.ratio)) ? Number(pCfg.ratio) : 6;

      const thrField = el("div", "pear-field");
      const thrLbl = el("span", "", L(`Порог срабатывания: ${thrVal} dB`, `Threshold: ${thrVal} dB`));
      const thrIn = el("input");
      thrIn.type = "range";
      thrIn.min = "-60";
      thrIn.max = "0";
      thrIn.step = "1";
      thrIn.value = String(thrVal);
      thrIn.setAttribute("aria-label", L("Порог срабатывания", "Threshold"));
      thrIn.addEventListener("input", () => {
        const v = Number(thrIn.value);
        thrLbl.textContent = L(`Порог срабатывания: ${v} dB`, `Threshold: ${v} dB`);
        const rt = window.__PEAR_PLUGINS__ && window.__PEAR_PLUGINS__.getRuntime ? window.__PEAR_PLUGINS__.getRuntime() : null;
        if (rt && rt.compressorNode) rt.compressorNode.threshold.value = v;
      });
      thrIn.addEventListener("change", () => patchFn({ threshold: Number(thrIn.value) }));
      thrField.appendChild(thrLbl);
      thrField.appendChild(thrIn);
      grid.appendChild(thrField);

      const ratField = el("div", "pear-field");
      const ratLbl = el("span", "", L(`Коэффициент сжатия: ${ratioVal}:1`, `Ratio: ${ratioVal}:1`));
      const ratIn = el("input");
      ratIn.type = "range";
      ratIn.min = "1";
      ratIn.max = "20";
      ratIn.step = "1";
      ratIn.value = String(ratioVal);
      ratIn.setAttribute("aria-label", L("Коэффициент сжатия", "Ratio"));
      ratIn.addEventListener("input", () => {
        const v = Number(ratIn.value);
        ratLbl.textContent = L(`Коэффициент сжатия: ${v}:1`, `Ratio: ${v}:1`);
        const rt = window.__PEAR_PLUGINS__ && window.__PEAR_PLUGINS__.getRuntime ? window.__PEAR_PLUGINS__.getRuntime() : null;
        if (rt && rt.compressorNode) rt.compressorNode.ratio.value = v;
      });
      ratIn.addEventListener("change", () => patchFn({ ratio: Number(ratIn.value) }));
      ratField.appendChild(ratLbl);
      ratField.appendChild(ratIn);
      grid.appendChild(ratField);

      box.appendChild(grid);
      return box;
    }

    if (plugin.id === "shortcuts") {
      const box = el("div", "pear-subconfig");
      const globalMap = pCfg.global || {};
      const localMap = pCfg.local || {};
      const grid = el("div", "pear-form-grid");
      grid.appendChild(createKeyCaptureField(L("Глобально: Пауза / Пуск", "Global: Play / Pause"), globalMap.playPause, (val) => patchFn({ global: { playPause: val } })));
      grid.appendChild(createKeyCaptureField(L("В окне: Пауза / Пуск", "In-App: Play / Pause"), localMap.playPause, (val) => patchFn({ local: { playPause: val } })));
      grid.appendChild(createKeyCaptureField(L("Глобально: Следующий трек", "Global: Next Track"), globalMap.next, (val) => patchFn({ global: { next: val } })));
      grid.appendChild(createKeyCaptureField(L("В окне: Следующий трек", "In-App: Next Track"), localMap.next, (val) => patchFn({ local: { next: val } })));
      grid.appendChild(createKeyCaptureField(L("Глобально: Предыдущий трек", "Global: Previous Track"), globalMap.previous, (val) => patchFn({ global: { previous: val } })));
      grid.appendChild(createKeyCaptureField(L("В окне: Предыдущий трек", "In-App: Previous Track"), localMap.previous, (val) => patchFn({ local: { previous: val } })));
      box.appendChild(grid);

      const errs = getRuntimeStatus().shortcutErrors || [];
      const warnBox = el("div", "pear-status-banner pear-status-banner--error");
      warnBox.id = "pear-shortcut-errors";
      if (errs.length) {
        warnBox.textContent = errs.map((e) => `${e.action} (${e.accelerator}): ${e.reason}`).join("; ");
      } else {
        warnBox.style.display = "none";
      }
      box.appendChild(warnBox);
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
        ? L("Ошибка сервера: ", "Server error: ") + apiStatus.error
        : (apiStatus.boundAddr
          ? L("Слушает http://", "Listening on http://") + apiStatus.boundAddr
          : (pCfg.enabled ? L("Запуск API-сервера...", "Starting API server...") : L("API-сервер остановлен", "API server stopped")));
      box.appendChild(banner);

      const grid = el("div", "pear-form-grid");
      const hostField = el("div", "pear-field");
      hostField.appendChild(el("span", "", L("Адрес (Hostname)", "Hostname")));
      const hostIn = el("input", "pear-input");
      hostIn.value = pCfg.hostname || "127.0.0.1";
      hostIn.addEventListener("change", () => patchFn({ hostname: hostIn.value.trim() || "127.0.0.1" }));
      hostField.appendChild(hostIn);
      grid.appendChild(hostField);

      const portField = el("div", "pear-field");
      portField.appendChild(el("span", "", L("Порт", "Port")));
      const portIn = el("input", "pear-input");
      portIn.type = "number";
      portIn.min = "1024";
      portIn.max = "65535";
      portIn.step = "1";
      portIn.value = String(pCfg.port || 26538);
      portIn.addEventListener("change", () => {
        const val = Math.max(1024, Math.min(65535, Math.round(Number(portIn.value) || 26538)));
        portIn.value = String(val);
        patchFn({ port: val });
      });
      portField.appendChild(portIn);
      grid.appendChild(portField);

      const authField = el("div", "pear-field");
      authField.appendChild(el("span", "", L("Авторизация (config.json)", "Auth Strategy (config.json)")));
      const sel = el("select", "pear-select");
      sel.disabled = true;
      for (const opt of ["AUTH_AT_FIRST", "NONE"]) {
        const o = el("option", "", opt);
        o.value = opt;
        if ((pCfg.authStrategy || "AUTH_AT_FIRST") === opt) o.selected = true;
        sel.appendChild(o);
      }
      authField.appendChild(sel);
      grid.appendChild(authField);
      box.appendChild(grid);

      const apiHostClean = (pCfg.hostname || "127.0.0.1").trim().replace(/^\[|\]$/g, "").toLowerCase();
      if (apiHostClean && apiHostClean !== "127.0.0.1" && apiHostClean !== "localhost" && apiHostClean !== "::1") {
        box.appendChild(el(
          "div",
          "pear-status-banner pear-status-banner--error",
          L(
            "Внимание: не-локальный адрес использует незашифрованный HTTP. Используйте только в доверенной сети или через TLS-прокси.",
            "Warning: non-loopback host uses plaintext HTTP. Use only on a trusted LAN or behind a TLS reverse proxy."
          )
        ));
      }

      const actionsRow = el("div", "pear-inline-row");
      const copyTokBtn = el("button", "pear-btn pear-btn--primary", L("Копировать Bearer-токен", "Copy Bearer Token"));
      copyTokBtn.type = "button";
      copyTokBtn.addEventListener("click", () => {
        sendIpc({ type: "copyApiToken", client_id: "pear-ui-client" });
      });
      const clearCliBtn = el("button", "pear-btn", L("Отозвать всех клиентов", "Revoke All Clients"));
      clearCliBtn.type = "button";
      clearCliBtn.addEventListener("click", () => {
        sendIpc({ type: "clearApiClients" });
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
          rev.setAttribute("aria-label", L("Отозвать ", "Revoke ") + cid);
          rev.addEventListener("click", () => {
            sendIpc({ type: "revokeApiClient", client_id: cid });
          });
          chip.appendChild(rev);
          cliWrap.appendChild(chip);
        }
        box.appendChild(cliWrap);
      }
      return box;
    }

    if (plugin.id === "mcp-server") {
      const box = el("div", "pear-subconfig");
      const mcpStatus = getRuntimeStatus().mcpServer || {};
      const computeMcpMeta = (hRaw, pRaw, authReq) => {
        const h = (hRaw || "127.0.0.1").trim() || "127.0.0.1";
        const ch = h.replace(/^\[|\]$/g, "");
        const lh = ch.toLowerCase();
        const loopback = lh === "127.0.0.1" || lh === "localhost" || lh === "::1";
        const connectH = (!ch || ch === "0.0.0.0")
          ? "127.0.0.1"
          : (ch === "::" || ch === "::1"
            ? "[::1]"
            : (ch.includes(":") ? `[${ch}]` : ch));
        const p = Math.max(1024, Math.min(65535, Math.round(Number(pRaw || 26539))));
        return {
          host: h,
          port: p,
          isLoopback: loopback,
          endpointUrl: `http://${connectH}:${p}/mcp`,
          effectiveAuthRequired: (authReq !== false) || !loopback,
        };
      };
      const initMeta = computeMcpMeta(pCfg.hostname, pCfg.port, pCfg.authRequired !== false);
      let currentEndpointUrl = initMeta.endpointUrl;

      const banner = el(
        "div",
        "pear-status-banner " + (mcpStatus.error ? "pear-status-banner--error" : "pear-status-banner--ok")
      );
      banner.id = "pear-mcp-status-banner";
      banner.textContent = mcpStatus.error
        ? L("Ошибка MCP-сервера: ", "MCP Server error: ") + mcpStatus.error
        : (mcpStatus.boundAddr
          ? L("Слушает http://", "Listening on http://") + mcpStatus.boundAddr + "/mcp"
          : (pCfg.enabled ? L("Запуск MCP-сервера...", "Starting MCP server...") : L("MCP-сервер остановлен", "MCP server stopped")));
      box.appendChild(banner);

      const tlsWarn = el(
        "div",
        "pear-status-banner pear-status-banner--error",
        L(
          "Внимание: не-локальный адрес использует незашифрованный HTTP. Bearer-токен и трафик не шифруются без TLS-прокси.",
          "Warning: non-loopback host uses plaintext HTTP. Bearer tokens and traffic are unencrypted without a TLS proxy."
        )
      );
      tlsWarn.style.display = initMeta.isLoopback ? "none" : "";
      box.appendChild(tlsWarn);

      const preview = el("pre", "pear-code-block");
      preview.id = "pear-mcp-code-preview";
      const updatePreview = (hVal, pVal, authVal) => {
        const meta = computeMcpMeta(hVal, pVal, authVal);
        currentEndpointUrl = meta.endpointUrl;
        tlsWarn.style.display = meta.isLoopback ? "none" : "";
        preview.textContent = JSON.stringify({
          mcpServers: {
            ripepear: meta.effectiveAuthRequired
              ? { url: meta.endpointUrl, headers: { Authorization: "Bearer <Copy Bearer Token>" } }
              : { url: meta.endpointUrl },
            "ripepear-stdio": {
              command: "ripepear.exe",
              args: ["--mcp-stdio"],
            },
          },
        }, null, 2);
      };

      const grid = el("div", "pear-form-grid");
      const hostField = el("div", "pear-field");
      hostField.appendChild(el("span", "", L("Адрес (Hostname)", "Hostname")));
      const hostIn = el("input", "pear-input");
      hostIn.value = initMeta.host;
      hostIn.addEventListener("change", () => {
        const nextHost = hostIn.value.trim() || "127.0.0.1";
        patchFn({ hostname: nextHost });
        updatePreview(nextHost, portIn.value, pCfg.authRequired !== false);
      });
      hostField.appendChild(hostIn);
      grid.appendChild(hostField);

      const portField = el("div", "pear-field");
      portField.appendChild(el("span", "", L("Порт", "Port")));
      const portIn = el("input", "pear-input");
      portIn.type = "number";
      portIn.min = "1024";
      portIn.max = "65535";
      portIn.step = "1";
      portIn.value = String(initMeta.port);
      portIn.addEventListener("change", () => {
        const val = Math.max(1024, Math.min(65535, Math.round(Number(portIn.value) || 26539)));
        portIn.value = String(val);
        patchFn({ port: val });
        updatePreview(hostIn.value, val, pCfg.authRequired !== false);
      });
      portField.appendChild(portIn);
      grid.appendChild(portField);
      box.appendChild(grid);

      const authRow = createLabeledToggle(
        L("Требовать Bearer-токен (изменяется в config.json)", "Require Bearer Token (edit in config.json)"),
        pCfg.authRequired !== false,
        () => {}
      );
      const authToggleBtn = authRow.querySelector("button");
      if (authToggleBtn) authToggleBtn.disabled = true;
      box.appendChild(authRow);

      const actionsRow = el("div", "pear-inline-row");
      const copyCfgBtn = el("button", "pear-btn pear-btn--primary", L("Копировать JSON-конфиг MCP", "Copy MCP Config JSON"));
      copyCfgBtn.type = "button";
      copyCfgBtn.addEventListener("click", () => {
        sendIpc({ type: "copyMcpConfig" });
      });
      const copyTokBtn = el("button", "pear-btn", L("Копировать токен", "Copy Bearer Token"));
      copyTokBtn.type = "button";
      copyTokBtn.addEventListener("click", () => {
        sendIpc({ type: "copyMcpToken" });
      });
      const copyUrlBtn = el("button", "pear-btn", L("Копировать URL", "Copy Endpoint URL"));
      copyUrlBtn.type = "button";
      copyUrlBtn.addEventListener("click", () => {
        if (state.ctrl) {
          state.ctrl.copyText(currentEndpointUrl);
          state.ctrl.showToast(L("Скопировано: ", "Copied ") + currentEndpointUrl, 2000);
        }
      });
      actionsRow.appendChild(copyCfgBtn);
      actionsRow.appendChild(copyTokBtn);
      actionsRow.appendChild(copyUrlBtn);
      box.appendChild(actionsRow);

      updatePreview(initMeta.host, initMeta.port, pCfg.authRequired !== false);
      box.appendChild(preview);

      box.appendChild(
        el(
          "div",
          "pear-card-desc",
          L(
            "Предоставляет 22 инструмента MCP (плеер, очередь, поиск, рекомендации, плейлисты, история, тексты, плагины), 5 ресурсов и 3 промпта.",
            "Exposes 22 MCP tools (playback, queue, search_music, get_recommendations, browse_music, playlists, history, lyrics, plugins) + 5 resources & 3 prompts."
          )
        )
      );
      return box;
    }

    if (plugin.id === "equalizer") {
      const fuiStyle = Boolean(pCfg.fuiStyle);
      const box = el("div", "pear-subconfig" + (fuiStyle ? " pear-fui-rack" : ""));
      const presets = window.__PEAR_EQ_PRESETS__ || { Flat: new Array(10).fill(0) };
      const freqs = ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
      const bands = Array.isArray(pCfg.bands) ? pCfg.bands.slice() : new Array(10).fill(0);
      while (bands.length < 10) bands.push(0);
      let preampDb = Number(pCfg.preampDb || 0);

      box.appendChild(createLabeledToggle(L("Стиль FUI Cockpit", "FUI Cockpit style"), fuiStyle, (v) => {
        patchFn({ fuiStyle: v });
        renderBody();
      }));

      const toolbar = el("div", "pear-inline-row");
      const presetSel = el("select", "pear-select");
      const customOpt = el("option", "", L("Свой", "Custom"));
      customOpt.value = "";
      presetSel.appendChild(customOpt);
      for (const name of Object.keys(presets)) {
        const o = el("option", "", presetLabel(name));
        o.value = name;
        if (pCfg.preset === name) o.selected = true;
        presetSel.appendChild(o);
      }

      const preampLabel = el("span", "pear-meta-tag", `${L("Предусиление", "Preamp")}: ${preampDb >= 0 ? "+" : ""}${preampDb} dB`);
      const preampSlider = el("input");
      preampSlider.type = "range";
      preampSlider.min = "-12";
      preampSlider.max = "12";
      preampSlider.step = "1";
      preampSlider.value = String(preampDb);
      preampSlider.style.width = "100px";
      preampSlider.setAttribute("aria-label", L("Предусиление", "Preamp gain"));

      const resetBtn = el("button", "pear-btn", L("Сбросить", "Reset"));
      resetBtn.type = "button";

      toolbar.appendChild(el("span", "", L("Пресет", "Preset")));
      toolbar.appendChild(presetSel);
      toolbar.appendChild(preampLabel);
      toolbar.appendChild(preampSlider);
      toolbar.appendChild(resetBtn);
      box.appendChild(toolbar);

      const grid = el("div", "pear-eq-grid");
      const sliders = [];
      const readouts = [];
      const flushEq = (presetName) => {
        if (state.eqTimer) {
          clearTimeout(state.eqTimer);
          state.eqTimer = null;
        }
        state.eqFlushFn = null;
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
        preampLabel.textContent = `${L("Предусиление", "Preamp")}: +0 dB`;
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
        preampLabel.textContent = `${L("Предусиление", "Preamp")}: ${preampDb >= 0 ? "+" : ""}${preampDb} dB`;
        syncLive();
        clearTimeout(state.eqTimer);
        state.eqFlushFn = () => flushEq(undefined);
        state.eqTimer = setTimeout(() => flushEq(undefined), 180);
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
          clearTimeout(state.eqTimer);
          state.eqFlushFn = () => flushEq("");
          state.eqTimer = setTimeout(() => flushEq(""), 180);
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
      const scrobBanner = el(
        "div",
        "pear-status-banner " + (lastScrobble && !lastScrobble.ok ? "pear-status-banner--error" : "pear-status-banner--ok")
      );
      scrobBanner.id = "pear-scrobble-status";
      if (lastScrobble && lastScrobble.message) {
        scrobBanner.textContent = L("Последний скроббл: ", "Last scrobble: ") + lastScrobble.message;
      } else {
        scrobBanner.style.display = "none";
      }
      box.appendChild(scrobBanner);

      const pctField = el("div", "pear-field");
      const pctVal = Number(pCfg.scrobblePercentage || 50);
      const pctLbl = el("span", "", L(`Порог скробблинга: ${pctVal}%`, `Scrobble Threshold: ${pctVal}%`));
      const pctIn = el("input");
      pctIn.type = "range";
      pctIn.min = "10";
      pctIn.max = "100";
      pctIn.step = "5";
      pctIn.value = String(pctVal);
      pctIn.setAttribute("aria-label", L("Порог скробблинга", "Scrobble Threshold"));
      pctIn.addEventListener("input", () => {
        pctLbl.textContent = L(`Порог скробблинга: ${pctIn.value}%`, `Scrobble Threshold: ${pctIn.value}%`);
      });
      pctIn.addEventListener("change", () => patchFn({ scrobblePercentage: Number(pctIn.value) || 50 }));
      pctField.appendChild(pctLbl);
      pctField.appendChild(pctIn);
      box.appendChild(pctField);

      box.appendChild(createLabeledToggle(L("Скробблить подкасты и видео", "Scrobble non-music / podcasts"), Boolean(pCfg.scrobbleOtherMedia), (v) => patchFn({ scrobbleOtherMedia: v })));
      box.appendChild(createLabeledToggle(L("Включить Last.fm", "Last.fm Enabled"), Boolean(lfm.enabled), (v) => patchFn({ scrobblers: { lastfm: { enabled: v } } })));

      const lfmGrid = el("div", "pear-form-grid");
      const apiKeyField = el("div", "pear-field");
      apiKeyField.appendChild(el("span", "", "Last.fm API Key"));
      const apiKeyIn = el("input", "pear-input");
      apiKeyIn.placeholder = L("Вставьте API-ключ Last.fm", "Paste Last.fm API key");
      apiKeyIn.value = lfm.apiKey || "";
      apiKeyIn.addEventListener("change", () => patchFn({ scrobblers: { lastfm: { apiKey: apiKeyIn.value.trim() } } }));
      apiKeyField.appendChild(apiKeyIn);
      lfmGrid.appendChild(apiKeyField);

      const secretField = el("div", "pear-field");
      secretField.appendChild(el("span", "", "Last.fm API Secret"));
      const secretIn = el("input", "pear-input");
      secretIn.type = "password";
      secretIn.placeholder = lfm.hasSecret ? L("Сохранено (введите для замены)", "Configured (type to replace)") : L("Вставьте API Secret", "Paste Last.fm API secret");
      secretIn.addEventListener("change", () => {
        const val = secretIn.value.trim();
        if (val) patchFn({ scrobblers: { lastfm: { secret: val } } });
      });
      secretField.appendChild(secretIn);
      lfmGrid.appendChild(secretField);

      const lfmUrlField = el("div", "pear-field");
      lfmUrlField.appendChild(el("span", "", L("API-адрес Last.fm / Libre.fm", "Last.fm / Libre.fm API Root")));
      const lfmUrlIn = el("input", "pear-input");
      lfmUrlIn.value = lfm.apiRoot || "https://ws.audioscrobbler.com/2.0/";
      lfmUrlIn.addEventListener("change", () => {
        patchFn({ scrobblers: { lastfm: { apiRoot: lfmUrlIn.value.trim() || "https://ws.audioscrobbler.com/2.0/" } } });
      });
      lfmUrlField.appendChild(lfmUrlIn);
      lfmGrid.appendChild(lfmUrlField);

      const skField = el("div", "pear-field");
      skField.appendChild(el("span", "", L("Ключ сессии Last.fm (вручную)", "Last.fm Session Key (manual)")));
      const skIn = el("input", "pear-input");
      skIn.type = "password";
      skIn.placeholder = lfm.hasSessionKey ? L("Сохранено (введите для замены)", "Configured (type to replace)") : L("Вставьте session key", "Paste Last.fm session key");
      skIn.addEventListener("change", () => {
        const val = skIn.value.trim();
        if (val) patchFn({ scrobblers: { lastfm: { sessionKey: val } } });
      });
      skField.appendChild(skIn);
      lfmGrid.appendChild(skField);
      box.appendChild(lfmGrid);

      const oauthRow = el("div", "pear-inline-row");
      const startAuthBtn = el("button", "pear-btn pear-btn--primary", L("Подключить Last.fm", "Connect Last.fm"));
      startAuthBtn.type = "button";
      startAuthBtn.addEventListener("click", () => {
        sendIpc({ type: "lastFmStartAuth" });
      });
      const finishAuthBtn = el("button", "pear-btn", L("Завершить вход", "Complete Auth"));
      finishAuthBtn.type = "button";
      finishAuthBtn.addEventListener("click", () => {
        sendIpc({ type: "lastFmFinishAuth" });
      });
      const skBadge = el("span", "pear-meta-tag", lfm.hasSessionKey ? L("Подключено", "Connected") : L("Не подключено", "Not connected"));
      oauthRow.appendChild(startAuthBtn);
      oauthRow.appendChild(finishAuthBtn);
      oauthRow.appendChild(skBadge);
      box.appendChild(oauthRow);

      const lbToggleRow = createLabeledToggle(L("Включить ListenBrainz", "ListenBrainz Enabled"), Boolean(lb.enabled), (v) => patchFn({ scrobblers: { listenbrainz: { enabled: v } } }));
      const lbToggleBtn = lbToggleRow.querySelector("button.pear-toggle");
      box.appendChild(lbToggleRow);
      const lbGrid = el("div", "pear-form-grid");
      const lbField = el("div", "pear-field");
      lbField.appendChild(el("span", "", L("Токен ListenBrainz", "ListenBrainz Token")));
      const lbIn = el("input", "pear-input");
      lbIn.type = "password";
      lbIn.placeholder = lb.hasToken ? L("Сохранено (введите для замены)", "Configured (type to replace)") : L("Вставьте токен", "Paste user token");
      lbIn.addEventListener("change", () => {
        const val = lbIn.value.trim();
        if (val) {
          if (lbToggleBtn) {
            lbToggleBtn.classList.add("on");
            lbToggleBtn.setAttribute("aria-checked", "true");
          }
          patchFn({ scrobblers: { listenbrainz: { enabled: true, token: val } } });
        }
      });
      lbField.appendChild(lbIn);
      lbGrid.appendChild(lbField);

      const lbUrlField = el("div", "pear-field");
      lbUrlField.appendChild(el("span", "", L("API-адрес ListenBrainz", "ListenBrainz API URL")));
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
      fmtField.appendChild(el("span", "", L("Формат аудио", "Audio Format")));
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
      qualField.appendChild(el("span", "", L("Качество звука", "Audio Quality")));
      const qSel = el("select", "pear-select");
      for (const [val, lbl] of [["0", L("Лучшее (0)", "Best (0)")], ["320K", "320 kbps"], ["192K", "192 kbps"], ["128K", "128 kbps"]]) {
        const o = el("option", "", lbl);
        o.value = val;
        if ((pCfg.audioQuality || "0") === val) o.selected = true;
        qSel.appendChild(o);
      }
      qSel.addEventListener("change", () => patchFn({ audioQuality: qSel.value }));
      qualField.appendChild(qSel);
      grid.appendChild(qualField);

      const tplField = el("div", "pear-field");
      tplField.appendChild(el("span", "", L("Шаблон имени файла", "Filename Template")));
      const tplIn = el("input", "pear-input");
      tplIn.placeholder = "{artist} - {title}";
      tplIn.value = pCfg.template || "{artist} - {title}";
      tplIn.addEventListener("change", () => patchFn({ template: tplIn.value.trim() || "{artist} - {title}" }));
      tplField.appendChild(tplIn);
      grid.appendChild(tplField);
      box.appendChild(grid);

      const dirField = el("div", "pear-field");
      dirField.appendChild(el("span", "", L("Папка загрузок", "Download Folder")));
      const dirRow = el("div", "pear-inline-row");
      const dirIn = el("input", "pear-input");
      dirIn.style.flex = "1";
      dirIn.readOnly = true;
      dirIn.placeholder = L("Выберите папку через «Обзор...»", "Choose folder via Browse...");
      dirIn.value = pCfg.downloadFolder || "";
      const browseBtn = el("button", "pear-btn", L("Обзор...", "Browse..."));
      browseBtn.type = "button";
      browseBtn.addEventListener("click", () => {
        sendIpc({ type: "pickDownloadFolder" });
      });
      dirRow.appendChild(dirIn);
      dirRow.appendChild(browseBtn);
      dirField.appendChild(dirRow);
      box.appendChild(dirField);
      return box;
    }

    if (plugin.id === "synced-lyrics") {
      const box = el("div", "pear-subconfig");

      const srcField = el("div", "pear-field");
      srcField.appendChild(el("span", "", L("Источник текста", "Lyrics source")));
      const srcSel = el("select", "pear-select");
      const sources = [
        ["auto", L("Авто (LRCLIB, затем NetEase, Lyrics.ovh и YouTube Music)", "Auto (LRCLIB, NetEase, Lyrics.ovh, YouTube Music)")],
        ["lrclib", "LRCLIB"],
        ["netease", "NetEase Cloud Music"],
        ["lyrics_ovh", L("Lyrics.ovh (без таймкодов)", "Lyrics.ovh (plain text)")],
        ["ytmusic", L("YouTube Music (встроенный)", "YouTube Music (built-in)")],
      ];
      for (const [val, lbl] of sources) {
        const o = el("option", "", lbl);
        o.value = val;
        if ((pCfg.source || "auto") === val) o.selected = true;
        srcSel.appendChild(o);
      }
      srcSel.addEventListener("change", () => {
        patchFn({ source: srcSel.value });
        if (state.ctrl && typeof state.ctrl.requestLyrics === "function") {
          state.ctrl.requestLyrics(srcSel.value);
        }
      });
      srcField.appendChild(srcSel);
      box.appendChild(srcField);

      box.appendChild(createLabeledToggle(
        L("Открывать панель автоматически при запуске", "Open lyrics panel automatically on launch"),
        Boolean(pCfg.autoOpenPanel),
        (v) => patchFn({ autoOpenPanel: v })
      ));
      box.appendChild(createLabeledToggle(L("Показывать таймкоды [мм:сс]", "Show time codes [mm:ss]"), Boolean(pCfg.showTimeCodes), (v) => patchFn({ showTimeCodes: v })));
      box.appendChild(createLabeledToggle(L("Показывать обычный текст, если нет синхронного", "Show plain lyrics fallback"), pCfg.showLyricsEvenIfInexact !== false, (v) => {
        patchFn({ showLyricsEvenIfInexact: v });
        if (state.ctrl && typeof state.ctrl.requestLyrics === "function") {
          state.ctrl.requestLyrics();
        }
      }));

      const apiField = el("div", "pear-field");
      apiField.appendChild(el("span", "", L("URL сервера LRCLIB", "LRCLIB API URL")));
      const apiIn = el("input", "pear-input");
      apiIn.value = pCfg.apiURL || "https://lrclib.net";
      apiIn.addEventListener("change", () => {
        patchFn({ apiURL: apiIn.value.trim() || "https://lrclib.net" });
        if (state.ctrl && typeof state.ctrl.requestLyrics === "function") {
          state.ctrl.requestLyrics();
        }
      });
      apiField.appendChild(apiIn);
      box.appendChild(apiField);
      return box;
    }

    if (plugin.id === "notifications") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle(L("Скрывать, когда окно в фокусе", "Hide when window is focused"), pCfg.hideWhenFocused !== false, (v) => patchFn({ hideWhenFocused: v })));
      box.appendChild(createLabeledToggle(L("Уведомлять при снятии паузы", "Notify on unpause"), Boolean(pCfg.unpauseNotification), (v) => patchFn({ unpauseNotification: v })));
      box.appendChild(createLabeledToggle(L("Компактная кнопка Next (>>)", "Compact Next button (>>)"), Boolean(pCfg.hideButtonText), (v) => patchFn({ hideButtonText: v })));
      const urgField = el("div", "pear-field");
      urgField.appendChild(el("span", "", L("Важность / звук", "Urgency / Sound")));
      const sel = el("select", "pear-select");
      for (const [val, lbl] of [["normal", L("Обычное", "Normal")], ["low", L("Без звука", "Silent (Low)")], ["high", L("Высокое", "High")]]) {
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
      box.appendChild(createLabeledToggle(L("Автоматически пропускать сегменты", "Auto-skip segments"), pCfg.autoSkip !== false, (v) => patchFn({ autoSkip: v })));
      box.appendChild(createLabeledToggle(L("Показывать уведомление с отменой", "Show skip toast with Undo"), pCfg.showSkipToast !== false, (v) => patchFn({ showSkipToast: v })));
      const catDefs = [
        ["sponsor", L("Спонсор", "sponsor")],
        ["intro", L("Интро", "intro")],
        ["outro", L("Аутро", "outro")],
        ["interaction", L("Призыв подписаться", "interaction")],
        ["selfpromo", L("Самореклама", "selfpromo")],
        ["music_offtopic", L("Не музыка", "music_offtopic")],
        ["preview", L("Превью", "preview")],
      ];
      const allCats = catDefs.map((d) => d[0]);
      const activeCats = Array.isArray(pCfg.categories)
        ? pCfg.categories.slice()
        : ["sponsor", "intro", "outro", "interaction", "selfpromo", "music_offtopic"];
      const catWrap = el("div", "pear-chip-list");
      for (const [cat, label] of catDefs) {
        catWrap.appendChild(
          createCheckChip(label, activeCats.includes(cat), (checked) => {
            const next = allCats.filter((c) => (c === cat ? checked : activeCats.includes(c)));
            activeCats.length = 0;
            activeCats.push(...next);
            patchFn({ categories: next });
          })
        );
      }
      box.appendChild(catWrap);

      const apiField = el("div", "pear-field");
      apiField.appendChild(el("span", "", L("URL сервера SponsorBlock", "SponsorBlock API URL")));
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
      const outLbl = el("span", "", L(`Затухание: ${(outMs / 1000).toFixed(1)} с`, `Fade Out: ${(outMs / 1000).toFixed(1)}s`));
      const outIn = el("input");
      outIn.type = "range";
      outIn.min = "0";
      outIn.max = "6000";
      outIn.step = "250";
      outIn.value = String(outMs);
      outIn.setAttribute("aria-label", L("Затухание", "Fade Out"));
      outIn.addEventListener("input", () => { outLbl.textContent = L(`Затухание: ${(Number(outIn.value) / 1000).toFixed(1)} с`, `Fade Out: ${(Number(outIn.value) / 1000).toFixed(1)}s`); });
      outIn.addEventListener("change", () => patchFn({ fadeOutMs: Number(outIn.value) }));
      outField.appendChild(outLbl);
      outField.appendChild(outIn);
      grid.appendChild(outField);

      const inField = el("div", "pear-field");
      const inLbl = el("span", "", L(`Нарастание: ${(inMs / 1000).toFixed(1)} с`, `Fade In: ${(inMs / 1000).toFixed(1)}s`));
      const inIn = el("input");
      inIn.type = "range";
      inIn.min = "250";
      inIn.max = "6000";
      inIn.step = "250";
      inIn.value = String(inMs);
      inIn.setAttribute("aria-label", L("Нарастание", "Fade In"));
      inIn.addEventListener("input", () => { inLbl.textContent = L(`Нарастание: ${(Number(inIn.value) / 1000).toFixed(1)} с`, `Fade In: ${(Number(inIn.value) / 1000).toFixed(1)}s`); });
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
      const rateLbl = el("span", "", L(`Скорость: ${rate.toFixed(2)}x`, `Speed: ${rate.toFixed(2)}x`));
      const rateIn = el("input");
      rateIn.type = "range";
      rateIn.min = "0.25";
      rateIn.max = "2.0";
      rateIn.step = "0.05";
      rateIn.value = String(rate);
      rateIn.setAttribute("aria-label", L("Скорость воспроизведения", "Playback speed"));
      rateIn.addEventListener("input", () => {
        rateLbl.textContent = L(`Скорость: ${Number(rateIn.value).toFixed(2)}x`, `Speed: ${Number(rateIn.value).toFixed(2)}x`);
      });
      rateIn.addEventListener("change", () => patchFn({ playbackSpeed: Number(rateIn.value) || 1.0 }));
      rateField.appendChild(rateLbl);
      rateField.appendChild(rateIn);
      box.appendChild(rateField);
      box.appendChild(createLabeledToggle(L("Varispeed (менять тональность вместе со скоростью)", "Varispeed (link pitch to playback speed)"), Boolean(pCfg.varispeed), (v) => patchFn({ varispeed: v })));
      return box;
    }

    if (plugin.id === "video-toggle") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle(L("Скрыть видеопоток", "Hide Video Player"), Boolean(pCfg.hideVideo), (v) => patchFn({ hideVideo: v })));
      box.appendChild(createLabeledToggle(L("Предпочитать вкладку «Трек», если доступна", "Prefer Song mode tab when available"), pCfg.forceSongMode !== false, (v) => patchFn({ forceSongMode: v })));
      box.appendChild(createLabeledToggle(L("Снижать качество видео, когда оно скрыто", "Reduce video quality when hidden"), pCfg.reduceQualityWhenHidden !== false, (v) => patchFn({ reduceQualityWhenHidden: v })));
      return box;
    }

    if (plugin.id === "discord") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle(L("Скрыть оставшееся время", "Hide Duration Left"), Boolean(pCfg.hideDurationLeft), (v) => patchFn({ hideDurationLeft: v })));
      box.appendChild(createLabeledToggle(L("Скрыть кнопку GitHub", "Hide GitHub Button"), Boolean(pCfg.hideGitHubButton), (v) => patchFn({ hideGitHubButton: v })));
      box.appendChild(createLabeledToggle(L("Очищать статус на паузе (по таймауту)", "Clear status when paused (timeout)"), pCfg.activityTimeoutEnabled !== false, (v) => patchFn({ activityTimeoutEnabled: v })));
      return box;
    }

    if (plugin.id === "quality-changer") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", L("Предпочтительное качество", "Preferred Quality")));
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
      box.appendChild(createLabeledToggle(L("Отключить субтитры", "Disable Captions"), Boolean(pCfg.disableCaptions), (v) => patchFn({ disableCaptions: v })));
      const langField = el("div", "pear-field");
      langField.appendChild(el("span", "", L("Предпочтительный язык (например: ru, en)", "Preferred Language (e.g. en, ru)")));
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
      field.appendChild(el("span", "", L("Устройство вывода звука", "Audio Output Device")));
      const sel = el("select", "pear-select");
      const defOpt = el("option", "", L("Системное по умолчанию", "System Default"));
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
      box.appendChild(createLabeledToggle(L("Плавное затухание за 10 секунд", "Fade out last 10 seconds"), pCfg.fadeOut !== false, (v) => patchFn({ fadeOut: v })));
      const row = el("div", "pear-inline-row");
      for (const m of [15, 30, 60]) {
        const b = el("button", "pear-btn", L(`${m} мин`, `Start ${m}m`));
        b.type = "button";
        b.addEventListener("click", () => { if (window.__PEAR_SLEEP_TIMER__) window.__PEAR_SLEEP_TIMER__.start(m); });
        row.appendChild(b);
      }
      const endBtn = el("button", "pear-btn", L("Конец трека", "End of Track"));
      endBtn.type = "button";
      endBtn.addEventListener("click", () => { if (window.__PEAR_SLEEP_TIMER__) window.__PEAR_SLEEP_TIMER__.endOfTrack(); });
      const stopBtn = el("button", "pear-btn", L("Отменить", "Cancel"));
      stopBtn.type = "button";
      stopBtn.addEventListener("click", () => { if (window.__PEAR_SLEEP_TIMER__) window.__PEAR_SLEEP_TIMER__.cancel(); });
      row.appendChild(endBtn);
      row.appendChild(stopBtn);
      box.appendChild(row);
      return box;
    }

    if (plugin.id === "mini-player") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle(L("Поверх всех окон в мини-плеере", "Always on top in Mini Player"), pCfg.alwaysOnTop !== false, (v) => patchFn({ alwaysOnTop: v })));
      const btn = el("button", "pear-btn pear-btn--primary", L("Переключить мини-плеер", "Toggle Mini Player"));
      btn.type = "button";
      btn.addEventListener("click", () => {
        const cur = Boolean(getRuntimeStatus().miniPlayerActive);
        sendIpc({ type: "setMiniPlayer", enabled: !cur });
      });
      box.appendChild(btn);
      return box;
    }

    if (plugin.id === "auto-pause") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle(L("Пауза при блокировке Windows / сне", "Pause on Windows lock / sleep"), pCfg.pauseOnLock !== false, (v) => patchFn({ pauseOnLock: v })));
      box.appendChild(createLabeledToggle(L("Продолжать после разблокировки", "Resume when unlocked"), Boolean(pCfg.resumeOnUnlock), (v) => patchFn({ resumeOnUnlock: v })));
      box.appendChild(createLabeledToggle(L("Пауза при активном микрофоне (звонки)", "Pause when microphone is active (calls)"), pCfg.pauseOnMicActive !== false, (v) => patchFn({ pauseOnMicActive: v })));
      box.appendChild(createLabeledToggle(L("Продолжать, когда микрофон освободится", "Resume when microphone becomes idle"), Boolean(pCfg.resumeOnMicIdle), (v) => patchFn({ resumeOnMicIdle: v })));
      return box;
    }

    if (plugin.id === "resume-position") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle(L("Перематывать автоматически при загрузке", "Auto-seek on track load"), pCfg.autoSeek !== false, (v) => patchFn({ autoSeek: v })));
      const minField = el("div", "pear-field");
      minField.appendChild(el("span", "", L("Минимальная длительность трека (сек)", "Min Track Duration (sec)")));
      const minIn = el("input", "pear-input");
      minIn.type = "number";
      minIn.min = "30";
      minIn.value = String(pCfg.minDurationSecs || 300);
      minIn.addEventListener("change", () => {
        const val = Math.max(30, Number(minIn.value) || 300);
        minIn.value = String(val);
        patchFn({ minDurationSecs: val });
      });
      minField.appendChild(minIn);
      box.appendChild(minField);
      const clrBtn = el("button", "pear-btn", L("Очистить сохранённые позиции", "Clear Saved Positions"));
      clrBtn.type = "button";
      clrBtn.addEventListener("click", () => {
        try { localStorage.removeItem("pear_resume_positions_v1"); } catch (_) {}
        if (state.ctrl) state.ctrl.showToast(L("Сохранённые позиции очищены", "Saved playback positions cleared"), 2000);
      });
      box.appendChild(clrBtn);
      return box;
    }

    if (plugin.id === "audio-profiles") {
      const box = el("div", "pear-subconfig");
      const presets = window.__PEAR_EQ_PRESETS__ || { Flat: new Array(10).fill(0) };
      const profiles = pCfg.profiles && typeof pCfg.profiles === "object" ? Object.assign({}, pCfg.profiles) : {};

      const devSel = el("select", "pear-select");
      const defOpt = el("option", "", L("Системное по умолчанию", "System Default"));
      defOpt.value = "default";
      devSel.appendChild(defOpt);
      populateAudioDevicesInto(devSel, "");

      const preSel = el("select", "pear-select");
      for (const name of Object.keys(presets)) {
        const o = el("option", "", presetLabel(name));
        o.value = name;
        preSel.appendChild(o);
      }

      const volIn = el("input", "pear-input");
      volIn.type = "number";
      volIn.min = "0";
      volIn.max = "100";
      volIn.placeholder = L("Громк. %", "Vol % (opt)");
      volIn.setAttribute("aria-label", L("Громкость профиля %", "Profile volume %"));
      volIn.style.maxWidth = "110px";

      const saveBtn = el("button", "pear-btn pear-btn--primary", L("Сохранить профиль", "Save Profile"));
      saveBtn.type = "button";
      saveBtn.addEventListener("click", () => {
        const sid = devSel.value || "default";
        const label = devSel.options[devSel.selectedIndex] ? devSel.options[devSel.selectedIndex].text : sid;
        const entry = { label, preset: preSel.value, bands: presets[preSel.value] || [] };
        if (volIn.value.trim() !== "") {
          const parsedVol = Number(volIn.value);
          if (Number.isFinite(parsedVol)) {
            entry.volume = Math.max(0, Math.min(100, parsedVol));
          }
        } else {
          entry.volume = null;
        }
        profiles[sid] = entry;
        patchFn({ profiles: { [sid]: entry } });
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
        box.appendChild(el("div", "pear-card-desc", L("Профили для устройств ещё не сохранены.", "No device profiles saved yet.")));
      } else {
        const list = el("div", "pear-chip-list");
        for (const [sid, prof] of entries) {
          const volTxt = typeof prof.volume === "number" ? `, ${prof.volume}%` : "";
          const chip = el("span", "pear-chip", `${prof.label || sid}: ${presetLabel(prof.preset)}${volTxt}`);
          const del = el("button", "pear-chip-del", "×");
          del.type = "button";
          del.setAttribute("aria-label", L("Удалить профиль", "Remove profile"));
          del.addEventListener("click", () => {
            delete profiles[sid];
            patchFn({ profiles: { [sid]: null } });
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
      const btn = el("button", "pear-btn pear-btn--primary", L("Открыть палитру команд (Ctrl+K)", "Open Command Palette (Ctrl+K)"));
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
      box.appendChild(createLabeledToggle(L("Сбрасывать повтор A-B при смене трека", "Clear A-B loop on track change"), pCfg.clearOnTrackChange !== false, (v) => patchFn({ clearOnTrackChange: v })));
      const clrBtn = el("button", "pear-btn", L("Удалить все закладки", "Clear All Bookmarks"));
      clrBtn.type = "button";
      clrBtn.addEventListener("click", () => {
        try { localStorage.removeItem("pear_bookmarks_v1"); } catch (_) {}
        if (state.ctrl) state.ctrl.showToast(L("Все закладки удалены", "All track bookmarks cleared"), 2000);
      });
      box.appendChild(clrBtn);
      return box;
    }

    if (plugin.id === "loudness-normalization") {
      const box = el("div", "pear-subconfig");
      const grid = el("div", "pear-form-grid");
      const tgtField = el("div", "pear-field");
      tgtField.appendChild(el("span", "", L("Целевая громкость", "Target Loudness")));
      const sel = el("select", "pear-select");
      for (const [val, lbl] of [
        [-16, L("-16 dB RMS (Тише)", "-16 dB RMS (Quiet)")],
        [-14, L("-14 dB RMS (Баланс)", "-14 dB RMS (Balanced)")],
        [-11, L("-11 dB RMS (Громче)", "-11 dB RMS (Loud)")],
      ]) {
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
      const boostLbl = el("span", "", L(`Макс. усиление: +${boostVal} dB`, `Max Boost: +${boostVal} dB`));
      const boostIn = el("input");
      boostIn.type = "range";
      boostIn.min = "0";
      boostIn.max = "12";
      boostIn.step = "1";
      boostIn.value = String(boostVal);
      boostIn.setAttribute("aria-label", L("Макс. усиление", "Max Boost"));
      boostIn.addEventListener("input", () => { boostLbl.textContent = L(`Макс. усиление: +${boostIn.value} dB`, `Max Boost: +${boostIn.value} dB`); });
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
      minField.appendChild(el("span", "", L("Мин. время прослушивания (сек)", "Min Play Time (sec)")));
      const minIn = el("input", "pear-input");
      minIn.type = "number";
      minIn.min = "5";
      minIn.max = "120";
      minIn.value = String(pCfg.minPlaySecs || 20);
      minIn.addEventListener("change", () => {
        const val = Math.max(5, Math.min(120, Math.round(Number(minIn.value) || 20)));
        minIn.value = String(val);
        patchFn({ minPlaySecs: val });
      });
      minField.appendChild(minIn);
      box.appendChild(minField);

      const tools = el("div", "pear-inline-row");
      const filterIn = el("input", "pear-input");
      filterIn.style.flex = "1";
      filterIn.placeholder = L("Поиск по истории...", "Filter history...");
      filterIn.value = state.histQuery || "";
      filterIn.addEventListener("input", () => {
        state.histQuery = filterIn.value;
        clearTimeout(state.histTimer);
        state.histTimer = setTimeout(() => {
          sendIpc({ type: "requestHistory", query: state.histQuery || "", limit: 80 });
        }, 150);
      });
      for (const fmt of ["json", "csv", "m3u"]) {
        const expBtn = el("button", "pear-btn", L("Экспорт ", "Export ") + fmt.toUpperCase());
        expBtn.type = "button";
        expBtn.addEventListener("click", () => {
          sendIpc({ type: "exportHistory", format: fmt });
        });
        tools.appendChild(expBtn);
      }
      const clrBtn = el("button", "pear-btn", L("Очистить", "Clear"));
      clrBtn.type = "button";
      clrBtn.addEventListener("click", () => {
        sendIpc({ type: "clearHistory" });
      });
      tools.appendChild(filterIn);
      tools.appendChild(clrBtn);
      box.appendChild(tools);

      const histList = el("div", "pear-history-list");
      histList.id = "pear-history-list";
      renderHistoryListInto(histList, getRuntimeStatus().history);
      box.appendChild(histList);

      return box;
    }

    if (plugin.id === "quick-track-actions") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", L("Шаблон копирования", "Copy Format Template")));
      const input = el("input", "pear-input");
      input.value = pCfg.copyTemplate || "{artist} - {title}";
      input.addEventListener("change", () => patchFn({ copyTemplate: input.value || "{artist} - {title}" }));
      field.appendChild(input);
      box.appendChild(field);
      box.appendChild(createLabeledToggle(L("Убирать поддомен music. в скопированных ссылках", "Strip 'music.' from copied URLs"), Boolean(pCfg.stripMusicSubdomain), (v) => patchFn({ stripMusicSubdomain: v })));
      return box;
    }

    if (plugin.id === "auto-confirm-when-paused") {
      const box = el("div", "pear-subconfig");
      box.appendChild(createLabeledToggle(L("Показывать уведомление при автоподтверждении", "Show toast when dialog is auto-confirmed"), Boolean(pCfg.showToast), (v) => patchFn({ showToast: v })));
      return box;
    }

    if (plugin.id === "auth-proxy-adapter") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", L("HTTP / SOCKS5 прокси", "HTTP / SOCKS5 Proxy URL")));
      const input = el("input", "pear-input");
      input.placeholder = "http://127.0.0.1:8080";
      input.value = pCfg.proxy || "";
      input.addEventListener("change", () => patchFn({ proxy: input.value.trim() }));
      field.appendChild(input);
      box.appendChild(field);
      if (pCfg.hasProxyAuth) {
        box.appendChild(el("div", "pear-card-desc", L(
          "Учётные данные прокси сохранены (введите полный URL с user:pass@ чтобы заменить).",
          "Proxy credentials are saved (enter a full user:pass@ URL to replace)."
        )));
      }
      box.appendChild(el("div", "pear-card-desc", L(
        "Изменения прокси применяются после перезапуска RipePear.",
        "Proxy changes take effect after restarting RipePear."
      )));
      return box;
    }

    if (plugin.id === "tuna-obs") {
      const box = el("div", "pear-subconfig");
      const grid = el("div", "pear-form-grid");
      const hostField = el("div", "pear-field");
      hostField.appendChild(el("span", "", L("Локальный адрес (loopback)", "Host (loopback only)")));
      const hostIn = el("input", "pear-input");
      hostIn.value = pCfg.host || "127.0.0.1";
      hostIn.addEventListener("change", () => patchFn({ host: hostIn.value.trim() || "127.0.0.1" }));
      hostField.appendChild(hostIn);
      grid.appendChild(hostField);

      const portField = el("div", "pear-field");
      portField.appendChild(el("span", "", L("Порт Tuna", "Tuna Port")));
      const portIn = el("input", "pear-input");
      portIn.type = "number";
      portIn.min = "1";
      portIn.max = "65535";
      portIn.value = String(pCfg.port || 1608);
      portIn.addEventListener("change", () => {
        const val = Math.max(1, Math.min(65535, Math.round(Number(portIn.value) || 1608)));
        portIn.value = String(val);
        patchFn({ port: val });
      });
      portField.appendChild(portIn);
      grid.appendChild(portField);
      box.appendChild(grid);
      box.appendChild(el("div", "pear-card-desc", L(
        "Поддерживаются только локальные адреса (127.0.0.1, localhost, ::1).",
        "Only loopback hosts (127.0.0.1, localhost, ::1) are allowed."
      )));
      return box;
    }

    if (plugin.id === "lumiastream") {
      const box = el("div", "pear-subconfig");
      const field = el("div", "pear-field");
      field.appendChild(el("span", "", L("URL Lumia Stream (loopback)", "Lumia Stream Endpoint (loopback only)")));
      const input = el("input", "pear-input");
      input.placeholder = "http://127.0.0.1:39231/api/send";
      input.value = pCfg.endpoint || "http://127.0.0.1:39231/api/send";
      input.addEventListener("change", () => patchFn({ endpoint: input.value.trim() || "http://127.0.0.1:39231/api/send" }));
      field.appendChild(input);
      box.appendChild(field);
      box.appendChild(el("div", "pear-card-desc", L(
        "Из соображений безопасности разрешён только локальный HTTP-адрес (loopback).",
        "For security, only loopback HTTP endpoints are allowed."
      )));
      return box;
    }

    if (plugin.id === "precise-volume") {
      const box = el("div", "pear-subconfig");
      const stepVal = Math.max(1, Math.min(20, Number(pCfg.steps || 2)));
      const field = el("div", "pear-field");
      const lbl = el("span", "", L(`Шаг колеса мыши: ${stepVal}%`, `Wheel Step: ${stepVal}%`));
      const slider = el("input");
      slider.type = "range";
      slider.min = "1";
      slider.max = "20";
      slider.step = "1";
      slider.value = String(stepVal);
      slider.setAttribute("aria-label", L("Шаг колеса мыши", "Wheel Step"));
      slider.addEventListener("input", () => {
        lbl.textContent = L(`Шаг колеса мыши: ${slider.value}%`, `Wheel Step: ${slider.value}%`);
      });
      slider.addEventListener("change", () => patchFn({ steps: Math.max(1, Math.min(20, Number(slider.value) || 2)) }));
      field.appendChild(lbl);
      field.appendChild(slider);
      box.appendChild(field);
      return box;
    }

    return null;
  }

  function renderHistoryListInto(container, payload) {
    if (!container) return;
    clearChildren(container);
    const entries = (payload && Array.isArray(payload.entries)) ? payload.entries : [];
    if (!entries.length) {
      container.appendChild(el("div", "pear-card-desc", L("История пока пуста. Включите любой трек.", "No tracks recorded yet.")));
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

  function runtimeLabel(runtime) {
    if (runtime === "backend") return L("Фон", "backend");
    if (runtime === "hybrid") return L("Гибрид", "hybrid");
    return runtime;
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
      if (q) {
        const hay = `${plugin.name || ""} ${plugin.nameEn || ""} ${plugin.description || ""} ${plugin.id || ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    const countEl = state.overlay && state.overlay.querySelector(".pear-header-count");
    if (countEl) {
      countEl.textContent = filtered.length === catalog.length ? `${catalog.length}` : `${filtered.length} / ${catalog.length}`;
    }

    if (!filtered.length) {
      const empty = el("div", "pear-empty-state");
      empty.appendChild(el("div", "", L("По вашему запросу плагины не найдены.", "No plugins match the current filter.")));
      const resetBtn = el("button", "pear-btn", L("Сбросить фильтры", "Reset filters"));
      resetBtn.type = "button";
      resetBtn.addEventListener("click", () => {
        state.search = "";
        state.category = "all";
        const sIn = state.overlay && state.overlay.querySelector(".pear-search-input");
        if (sIn) sIn.value = "";
        renderBody(true);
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

      const card = el("div", "pear-card" + (enabled ? " is-enabled" : ""));
      const row = el("div", "pear-card-row");

      const main = el("div", "pear-card-main");
      const info = el("div", "pear-card-info");
      const titleLine = el("div", "pear-card-title", plugin.name);
      if (plugin.runtime !== "frontend") {
        titleLine.appendChild(el("span", "pear-runtime-note", runtimeLabel(plugin.runtime)));
      }
      info.appendChild(titleLine);
      info.appendChild(el("div", "pear-card-desc", plugin.description));
      main.appendChild(info);

      const actions = el("div", "pear-card-actions");
      if (enabled && hasConfig) {
        const cfgBtn = el("button", "pear-cfg-btn");
        cfgBtn.type = "button";
        cfgBtn.setAttribute("data-pear-focus", "cfg:" + plugin.id);
        cfgBtn.setAttribute("aria-expanded", String(isExpanded));
        cfgBtn.appendChild(el("span", "", t("settings.configure", L("Настроить", "Configure"))));
        cfgBtn.appendChild(createSvgIcon(ICONS.chevron, "pear-cfg-chevron"));
        cfgBtn.addEventListener("click", () => {
          const expanding = !state.expandedPlugins.has(plugin.id);
          if (expanding) {
            state.expandedPlugins.add(plugin.id);
            if (plugin.id === "local-history") {
              sendIpc({ type: "requestHistory", query: state.histQuery || "", limit: 80 });
            }
          } else {
            state.expandedPlugins.delete(plugin.id);
          }
          renderBody();
        });
        actions.appendChild(cfgBtn);
      }

      const toggle = createToggle(enabled, (next) => {
        if (!state.bootstrap.config.plugins[plugin.id]) state.bootstrap.config.plugins[plugin.id] = {};
        state.bootstrap.config.plugins[plugin.id].enabled = next;
        if (next && hasConfig) {
          state.expandedPlugins.add(plugin.id);
          if (plugin.id === "local-history") {
            sendIpc({ type: "requestHistory", query: state.histQuery || "", limit: 80 });
          }
        } else {
          state.expandedPlugins.delete(plugin.id);
        }
        sendIpc({ type: "setPluginEnabled", plugin_id: plugin.id, enabled: next });
        renderBody();
      }, L("Переключить ", "Toggle ") + plugin.name);
      toggle.setAttribute("data-pear-focus", "toggle:" + plugin.id);
      actions.appendChild(toggle);

      row.appendChild(main);
      row.appendChild(actions);
      card.appendChild(row);

      if (isExpanded) {
        const sub = renderSubConfig(plugin, pCfg, (patch) => {
          if (!state.bootstrap.config.plugins[plugin.id] || typeof state.bootstrap.config.plugins[plugin.id] !== "object") {
            state.bootstrap.config.plugins[plugin.id] = { enabled: true };
          }
          deepMerge(state.bootstrap.config.plugins[plugin.id], patch);
          sendIpc({ type: "updatePluginConfig", plugin_id: plugin.id, patch });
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
            sendIpc({ type: "setAppOption", key, value: next });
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
        sendIpc({ type: "setAppOption", key, value: nextVal });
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
      input.style.width = "min(220px, 100%)";
      input.placeholder = placeholder;
      input.value = opts[key] || "";
      input.addEventListener("change", () => {
        const trimmed = input.value.trim();
        const nextVal = key === "customWindowTitle" && !trimmed ? null : trimmed;
        opts[key] = nextVal;
        sendIpc({ type: "setAppOption", key, value: nextVal });
      });
      row.appendChild(info);
      row.appendChild(input);
      card.appendChild(row);
      return card;
    };

    renderOptionGroup(body, L("Окно и трей", "Window & Tray"), [
      makeBoolCard("alwaysOnTop", L("Поверх всех окон", "Always on top"), L("Удерживать окно поверх других приложений", "Keep the window above other applications")),
      makeBoolCard("tray", L("Иконка в трее", "System tray"), L("Сворачивать в область уведомлений вместо выхода", "Minimize to system tray instead of exiting")),
      makeBoolCard(
        "appVisible",
        L("Запускать свёрнутым в трей", "Start minimized to tray"),
        L("Запуск в скрытом виде (автоматически включает иконку в трее)", "Launch hidden in the system tray (enables tray icon automatically)"),
        (o) => o.appVisible === false,
        (o, next) => {
          o.appVisible = !next;
          sendIpc({ type: "setAppOption", key: "appVisible", value: !next });
          if (next && !o.tray) {
            o.tray = true;
            sendIpc({ type: "setAppOption", key: "tray", value: true });
          }
        }
      ),
      makeBoolCard("trayClickPlayPause", L("Клик по трею переключает паузу", "Tray click toggles Play/Pause"), L("Левый клик по иконке управляет воспроизведением", "Left-clicking tray icon toggles playback")),
      makeBoolCard("hideMenu", L("Скрывать системное меню", "Hide native menu bar"), L("Автоскрытие верхней строки меню (нажмите Alt, чтобы показать)", "Auto-hide the top menu bar (press Alt to reveal)")),
      makeTextCard("customWindowTitle", L("Свой заголовок окна", "Custom Window Title"), L("Заменяет базовое название окна приложения", "Override the base application window title"), "RipePear"),
    ]);

    renderOptionGroup(body, L("Воспроизведение и интерфейс", "Playback & Interface"), [
      makeSelectCard("language", L("Язык интерфейса", "Language"), L("Язык меню, трея и настроек (системное меню обновляется после перезапуска)", "Interface language for menu, tray, and settings (menu updates on restart)"), [
        ["", L("Авто (система)", "Auto (System)")],
        ["en", "English"],
        ["ru", "Русский"],
      ]),
      makeBoolCard("resumeOnStart", L("Открывать последнюю страницу при запуске", "Resume last page on start"), L("Возвращает последний открытый адрес YouTube Music", "Reopen your last YouTube Music URL on launch")),
      makeTextCard("startingPage", L("Стартовая страница", "Starting Page"), L("Раздел YouTube Music при запуске (например: library или explore)", "Optional YouTube Music path (e.g. library or explore)"), "library"),
      makeBoolCard("removeUpgradeButton", L("Скрыть кнопку Upgrade", "Remove Upgrade button"), L("Убирает промо-баннеры и вкладку YouTube Music Premium", "Hide YouTube Music Premium promo entries")),
      makeSelectCard("likeButtons", L("Кнопки лайка и дизлайка", "Like / Dislike Buttons"), L("Управление видимостью кнопок оценки в панели плеера", "Control visibility of thumb rating buttons in the player bar"), [
        ["", L("По умолчанию", "Default")],
        ["hide", L("Скрыть", "Hide")],
        ["force", L("Всегда показывать", "Force Show")],
      ]),
      makeBoolCard("swapLikeButtonsOrder", L("Поменять местами лайк и дизлайк", "Swap Like / Dislike order"), L("Меняет порядок кнопок оценки в нижней панели", "Reverse thumb button order in player bar")),
    ]);

    renderOptionGroup(body, L("Сеть и система", "Network & System"), [
      makeBoolCard("autoUpdates", L("Проверять обновления автоматически", "Check for updates automatically"), L("Проверять новые релизы на GitHub при старте", "Check GitHub Releases for new versions on startup")),
      makeBoolCard("startAtLogin", L("Запуск при входе в систему", "Start at login"), L("Автозапуск RipePear вместе с Windows", "Launch RipePear automatically on Windows startup")),
      makeTextCard(
        "proxy",
        L("HTTP / SOCKS5 прокси", "HTTP / SOCKS5 Proxy"),
        ((state.bootstrap?.config?.plugins?.["auth-proxy-adapter"]?.hasGlobalProxyAuth)
          ? L("Учётные данные сохранены · применяется при следующем запуске", "Saved credentials · applied on next startup")
          : L("Применяется при следующем запуске приложения", "Proxy URL applied on next startup")),
        "http://127.0.0.1:8080"
      ),
      makeBoolCard("disableHardwareAcceleration", L("Отключить аппаратное ускорение", "Disable hardware acceleration"), L("Отключает GPU-рендеринг WebView2 (нужен перезапуск)", "Disable GPU rendering in WebView2 (takes effect on restart)")),
    ]);
  }

  function createDayNightSwitch(isDay, onToggle) {
    const btn = el("button", "pear-dn-switch" + (isDay ? " is-day" : ""));
    btn.type = "button";
    btn.setAttribute("role", "switch");
    btn.setAttribute("aria-checked", String(isDay));
    btn.setAttribute("aria-label", L("Переключатель светлой и тёмной темы", "Day and night theme switch"));

    const stars = svgEl("svg", { viewBox: "0 0 68 34", "aria-hidden": "true", class: "pear-dn-stars" });
    stars.appendChild(svgEl("circle", { cx: 48, cy: 10, r: 1.4, fill: "#dce5f7" }));
    stars.appendChild(svgEl("circle", { cx: 56, cy: 20, r: 1.1, fill: "#dce5f7" }));
    stars.appendChild(svgEl("circle", { cx: 42, cy: 22, r: 0.9, fill: "#b8c7e6" }));
    btn.appendChild(stars);

    const orb = el("span", "pear-dn-orb");
    orb.appendChild(createSvgIcon(ICONS.moon, "pear-dn-ico-moon"));
    orb.appendChild(createSvgIcon(ICONS.sun, "pear-dn-ico-sun"));
    btn.appendChild(orb);

    btn.addEventListener("click", () => onToggle(!isDay));
    return btn;
  }

  function renderThemesTab(body) {
    const opts = (state.bootstrap && state.bootstrap.config && state.bootstrap.config.options) || {};
    const themeList = Array.isArray(opts.themes) ? opts.themes : [];
    const activeBuiltinEntry = themeList.find((p) => typeof p === "string" && p.startsWith("builtin:"));
    const activeBuiltinId = activeBuiltinEntry ? activeBuiltinEntry.slice("builtin:".length) : null;
    const builtinThemes = (state.bootstrap && Array.isArray(state.bootstrap.builtinThemes)) ? state.bootstrap.builtinThemes : [];
    const activeMeta = builtinThemes.find((b) => b.id === activeBuiltinId) || null;
    const isDay = Boolean(activeMeta && activeMeta.mode === "light");
    if (activeBuiltinId && !isDay) {
      state.lastDarkThemeId = activeBuiltinId;
    }

    const applyBuiltin = (idOrNull) => {
      if (!opts.themes) opts.themes = [];
      opts.themes = opts.themes.filter((p) => !(typeof p === "string" && p.startsWith("builtin:")));
      if (idOrNull) opts.themes.unshift("builtin:" + idOrNull);
      sendIpc({ type: "setBuiltinTheme", id: idOrNull || null });
      renderBody();
    };

    // Day / Night Switch (Roman Cinis)
    const dnList = el("div", "pear-section-list");
    const dnCard = el("div", "pear-card");
    const dnRow = el("div", "pear-card-row");
    const dnInfo = el("div", "pear-card-info");
    dnInfo.appendChild(el("div", "pear-card-title", L("Режим День / Ночь", "Day / Night Mode")));
    dnInfo.appendChild(el("div", "pear-card-desc", isDay
      ? L("Сейчас включена светлая тема «Дневная бумага».", "Light theme \"Daylight Paper\" is active.")
      : L("Сейчас активна тёмная тема. Переключите для светлого оформления.", "Dark theme is active. Toggle for daylight styling.")));
    dnRow.appendChild(dnInfo);
    dnRow.appendChild(createDayNightSwitch(isDay, (toDay) => {
      if (toDay) {
        applyBuiltin("paper-daylight");
      } else {
        applyBuiltin(state.lastDarkThemeId || null);
      }
    }));
    dnCard.appendChild(dnRow);
    dnList.appendChild(dnCard);
    body.appendChild(dnList);

    // Built-in Themes Grid
    body.appendChild(el("div", "pear-section-heading", L("Встроенные темы", "Built-in Themes")));
    const grid = el("div", "pear-theme-grid");

    const makeThemeCard = (idOrNull, name, desc, modeLabel, swatches, isSelected) => {
      const card = el("button", "pear-theme-card" + (isSelected ? " active" : ""));
      card.type = "button";
      const swRow = el("div", "pear-theme-swatches");
      for (const col of swatches) {
        const sw = el("span", "pear-theme-swatch");
        sw.style.background = col;
        swRow.appendChild(sw);
      }
      const top = el("div", "pear-theme-card-top");
      top.appendChild(el("span", "pear-theme-name", name));
      top.appendChild(el("span", "pear-theme-mode", modeLabel));
      card.appendChild(swRow);
      card.appendChild(top);
      card.appendChild(el("div", "pear-theme-desc", desc));
      card.addEventListener("click", () => {
        if (idOrNull && modeLabel !== L("Светлая", "Light")) {
          state.lastDarkThemeId = idOrNull;
        }
        applyBuiltin(idOrNull);
      });
      return card;
    };

    grid.appendChild(makeThemeCard(
      null,
      L("Стандартная YouTube Music", "Default YouTube Music"),
      L("Оригинальная тёмная палитра без встроенных переопределений.", "Original YouTube Music dark palette without built-in overrides."),
      L("Тёмная", "Dark"),
      ["#030303", "#16181e", "#4cc764"],
      !activeBuiltinId
    ));

    for (const bt of builtinThemes) {
      grid.appendChild(makeThemeCard(
        bt.id,
        bt.name,
        bt.description,
        bt.mode === "light" ? L("Светлая", "Light") : L("Тёмная", "Dark"),
        bt.swatches || ["#121317", "#1b1e26", "#4cc764"],
        activeBuiltinId === bt.id
      ));
    }
    body.appendChild(grid);

    // Local CSS files
    body.appendChild(el("div", "pear-section-heading", L("Локальные CSS-файлы", "Local CSS Files")));
    const list = el("div", "pear-section-list");
    const topCard = el("div", "pear-card");
    const row = el("div", "pear-card-row");
    const info = el("div", "pear-card-info");
    info.appendChild(el("div", "pear-card-title", L("Пользовательские темы CSS", "Custom CSS Themes")));
    info.appendChild(el("div", "pear-card-desc", L("Подключайте локальные .css файлы поверх встроенной темы.", "Load local .css files on top of the selected built-in theme.")));
    const addBtn = el("button", "pear-btn pear-btn--primary", t("settings.add_css", L("Добавить CSS-файл", "Add CSS File")));
    addBtn.type = "button";
    addBtn.addEventListener("click", () => {
      sendIpc({ type: "addThemeFile" });
    });
    row.appendChild(info);
    row.appendChild(addBtn);
    topCard.appendChild(row);
    list.appendChild(topCard);

    const customFiles = themeList.filter((p) => typeof p === "string" && !p.startsWith("builtin:"));
    for (const path of customFiles) {
      const card = el("div", "pear-card");
      const r = el("div", "pear-card-row");
      r.appendChild(el("div", "pear-card-desc", path));
      const rm = el("button", "pear-btn", t("settings.remove", L("Удалить", "Remove")));
      rm.type = "button";
      rm.addEventListener("click", () => {
        sendIpc({ type: "removeThemeFile", path });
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
    info.appendChild(el("div", "pear-card-title", "RipePear"));
    info.appendChild(el("div", "pear-card-desc", L("Нативный клиент YouTube Music на tao, wry (WebView2), Tokio и Axum.", "Native tao, wry (WebView2), Tokio, and Axum client for YouTube Music.")));
    info.appendChild(el("div", "pear-card-desc", L("Версия: ", "Version: ") + ((state.bootstrap && state.bootstrap.version) || "0.6.2")));
    const st = state.ctrl && state.ctrl.getState ? state.ctrl.getState() : null;
    if (st && st.currentSong) {
      info.appendChild(el("div", "pear-card-desc", L("Текущий трек: ", "Current track: ") + st.currentSong.title + " - " + st.currentSong.artist));
    }
    row.appendChild(info);
    card.appendChild(row);
    list.appendChild(card);

    const updCard = el("div", "pear-card");
    const updRow = el("div", "pear-card-row");
    const updInfo = el("div", "pear-card-info");
    const updState = getRuntimeStatus().update || {};
    updInfo.appendChild(el("div", "pear-card-title", L("Обновления", "Updates")));
    const updDesc = el("div", "pear-card-desc");
    updDesc.id = "pear-update-status-desc";
    if (updState.checking) {
      updDesc.textContent = L("Проверка релизов на GitHub...", "Checking GitHub Releases...");
    } else if (updState.available) {
      updDesc.textContent = L("Доступно обновление: v", "New release available: v") + updState.available.version;
    } else if (updState.error) {
      updDesc.textContent = L("Ошибка проверки обновлений: ", "Update check error: ") + updState.error;
    } else {
      updDesc.textContent = L("Проверить наличие новой версии на GitHub Releases.", "Check GitHub Releases for a newer version.");
    }
    updInfo.appendChild(updDesc);

    const updActions = el("div", "pear-card-actions");
    const checkBtn = el("button", "pear-btn", updState.checking ? L("Проверка...", "Checking...") : L("Проверить обновления", "Check for Updates"));
    checkBtn.type = "button";
    checkBtn.disabled = Boolean(updState.checking);
    checkBtn.addEventListener("click", () => {
      sendIpc({ type: "checkForUpdates" });
    });
    updActions.appendChild(checkBtn);

    if (updState.available && updState.available.downloadUrl) {
      const instBtn = el("button", "pear-btn pear-btn--primary", L("Обновить и перезапустить", "Update & Restart"));
      instBtn.type = "button";
      instBtn.addEventListener("click", () => {
        sendIpc({ type: "installUpdate", download_url: updState.available.downloadUrl });
      });
      updActions.appendChild(instBtn);
    }

    updRow.appendChild(updInfo);
    updRow.appendChild(updActions);
    updCard.appendChild(updRow);
    list.appendChild(updCard);
    body.appendChild(list);
  }

  function syncRailLabels() {
    if (!state.overlay) return;
    const tabLabels = {
      plugins: t("settings.plugins", L("Плагины", "Plugins")),
      options: t("settings.options", L("Опции", "Options")),
      themes: t("settings.themes", L("Темы CSS", "CSS Themes")),
      about: t("settings.about", L("Статус", "Status")),
    };
    state.overlay.querySelectorAll(".pear-tab").forEach((btn) => {
      const id = btn.getAttribute("data-tab");
      const lbl = btn.querySelector(".pear-tab-lbl");
      if (lbl && tabLabels[id]) lbl.textContent = tabLabels[id];
    });
    const catHead = state.overlay.querySelector(".pear-rail-heading");
    if (catHead) catHead.textContent = t("settings.categories", L("Категории", "Categories"));
    const catLabels = {
      all: t("settings.all_categories", L("Все", "All")),
      enabled: t("settings.enabled_only", L("Включённые", "Enabled")),
      "core-ui": t("settings.cat_core_ui", L("Интерфейс", "Core & UI")),
      "audio-playback": t("settings.cat_audio", L("Звук и плеер", "Audio & Playback")),
      integrations: t("settings.cat_integrations", L("Интеграции", "Integrations")),
      "privacy-performance": t("settings.cat_privacy", L("Приватность", "Privacy & Perf")),
    };
    state.overlay.querySelectorAll(".pear-cat-btn").forEach((btn) => {
      const cat = btn.getAttribute("data-cat");
      const lbl = btn.querySelector(".pear-cat-lbl");
      if (lbl && catLabels[cat]) lbl.textContent = catLabels[cat];
    });
    const sIn = state.overlay.querySelector(".pear-search-input");
    if (sIn) {
      sIn.placeholder = t("settings.search_placeholder", L("Поиск плагинов...", "Search plugins..."));
      sIn.setAttribute("aria-label", sIn.placeholder);
    }
    const modal = state.overlay.querySelector(".pear-modal");
    if (modal) modal.setAttribute("aria-label", L("Настройки RipePear", "RipePear Settings"));
    const closeBtn = state.overlay.querySelector(".pear-close-btn");
    if (closeBtn) closeBtn.setAttribute("aria-label", L("Закрыть настройки", "Close settings"));
    const clearBtn = state.overlay.querySelector(".pear-search-clear");
    if (clearBtn) clearBtn.setAttribute("aria-label", L("Очистить поиск", "Clear search"));
  }

  function renderBody(resetScroll) {
    if (!state.overlay) return;
    if (state.eqTimer) {
      const flush = state.eqFlushFn;
      clearTimeout(state.eqTimer);
      state.eqTimer = null;
      state.eqFlushFn = null;
      if (typeof flush === "function") flush();
    }
    if (state.histTimer) {
      clearTimeout(state.histTimer);
      state.histTimer = null;
    }
    const body = state.overlay.querySelector(".pear-modal-body");
    if (!body) return;
    const prevScrollTop = resetScroll ? 0 : body.scrollTop;
    const activeBefore = document.activeElement;
    const activeWasInBody = Boolean(activeBefore && body.contains(activeBefore));
    const restoreFocusKey = activeWasInBody && activeBefore.getAttribute
      ? activeBefore.getAttribute("data-pear-focus")
      : null;
    clearChildren(body);

    syncRailLabels();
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
      plugins: t("settings.plugins", L("Плагины", "Plugins")),
      options: t("settings.options", L("Опции", "Options")),
      themes: t("settings.themes", L("Темы CSS", "CSS Themes")),
      about: t("settings.about", L("Статус", "Status")),
    };
    if (titleEl) titleEl.textContent = titles[state.activeTab] || L("Настройки", "Settings");
    if (countEl && state.activeTab !== "plugins") countEl.textContent = "";

    if (state.activeTab === "plugins") renderPluginsTab(body);
    else if (state.activeTab === "options") renderOptionsTab(body);
    else if (state.activeTab === "themes") renderThemesTab(body);
    else renderAboutTab(body);

    body.scrollTop = prevScrollTop;
    if (activeWasInBody) {
      let nextFocus = null;
      if (restoreFocusKey) {
        const candidates = body.querySelectorAll("[data-pear-focus]");
        for (let i = 0; i < candidates.length; i++) {
          if (candidates[i].getAttribute("data-pear-focus") === restoreFocusKey) {
            nextFocus = candidates[i];
            break;
          }
        }
      }
      const focusTarget = nextFocus || body;
      if (focusTarget && typeof focusTarget.focus === "function") {
        focusTarget.focus({ preventScroll: true });
      }
    }
  }

  function canScrollAxis(node, delta, vertical) {
    if (!node || node.nodeType !== 1) return false;
    const cs = getComputedStyle(node);
    const ov = vertical ? cs.overflowY : cs.overflowX;
    if (ov !== "auto" && ov !== "scroll" && ov !== "overlay") return false;
    if (vertical) {
      if (node.scrollHeight <= node.clientHeight + 1) return false;
      if (delta < 0) return node.scrollTop > 0;
      if (delta > 0) return node.scrollTop + node.clientHeight < node.scrollHeight - 1;
      return false;
    }
    if (node.scrollWidth <= node.clientWidth + 1) return false;
    if (delta < 0) return node.scrollLeft > 0;
    if (delta > 0) return node.scrollLeft + node.clientWidth < node.scrollWidth - 1;
    return false;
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
      let node = e.target && e.target.nodeType === 3 ? e.target.parentElement : e.target;
      let canScroll = false;
      while (node && node !== overlay) {
        if (
          (e.deltaY !== 0 && canScrollAxis(node, e.deltaY, true)) ||
          (e.deltaX !== 0 && canScrollAxis(node, e.deltaX, false))
        ) {
          canScroll = true;
          break;
        }
        node = node.parentElement;
      }
      if (!canScroll) {
        e.preventDefault();
      }
    }, { passive: false });

    const modal = el("div", "pear-modal");
    modal.tabIndex = -1;
    modal.setAttribute("role", "dialog");
    modal.setAttribute("aria-modal", "true");
    modal.setAttribute("aria-label", L("Настройки RipePear", "RipePear Settings"));
    const handleScrollKey = (e, allowSpace) => {
      if (e.ctrlKey || e.altKey || e.metaKey) return false;
      const bodyEl = overlay.querySelector(".pear-modal-body");
      const scrollable = Boolean(bodyEl && bodyEl.scrollHeight > bodyEl.clientHeight + 1);
      const step = bodyEl ? Math.max(120, Math.round(bodyEl.clientHeight * 0.8)) : 320;
      if (e.key === "PageDown") {
        e.preventDefault();
        if (scrollable) bodyEl.scrollTop += step;
        return true;
      }
      if (e.key === "PageUp") {
        e.preventDefault();
        if (scrollable) bodyEl.scrollTop -= step;
        return true;
      }
      if (e.key === "Home") {
        e.preventDefault();
        if (scrollable) bodyEl.scrollTop = 0;
        return true;
      }
      if (e.key === "End") {
        e.preventDefault();
        if (scrollable) bodyEl.scrollTop = bodyEl.scrollHeight;
        return true;
      }
      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (scrollable) bodyEl.scrollTop += 56;
        return true;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        if (scrollable) bodyEl.scrollTop -= 56;
        return true;
      }
      if (allowSpace && e.key === " ") {
        e.preventDefault();
        if (scrollable) bodyEl.scrollTop += e.shiftKey ? -step : step;
        return true;
      }
      return false;
    };

    const stopHotkeys = (e) => {
      e.stopPropagation();
      const targetTag = e.target && e.target.tagName;
      const inEditable = targetTag === "INPUT" || targetTag === "TEXTAREA" || targetTag === "SELECT";
      const onInteractive = inEditable || targetTag === "BUTTON" || targetTag === "A";
      if (e.type === "keydown" && e.key === "Tab") {
        const focusables = Array.from(
          modal.querySelectorAll('button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])')
        ).filter((node) => node.offsetParent !== null);
        if (focusables.length) {
          const first = focusables[0];
          const last = focusables[focusables.length - 1];
          if (e.shiftKey && (document.activeElement === first || !modal.contains(document.activeElement))) {
            e.preventDefault();
            last.focus();
          } else if (!e.shiftKey && document.activeElement === last) {
            e.preventDefault();
            first.focus();
          }
        }
        return;
      }
      if (e.type === "keydown" && e.key === "Escape") {
        e.preventDefault();
        window.__PEAR_SETTINGS__.close();
      } else if (
        e.type === "keydown" &&
        e.key === "/" &&
        state.activeTab === "plugins" &&
        !inEditable &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey
      ) {
        e.preventDefault();
        const sIn = overlay.querySelector(".pear-search-input");
        if (sIn) sIn.focus();
      } else if (e.type === "keydown" && !inEditable) {
        handleScrollKey(e, !onInteractive);
      }
    };
    modal.addEventListener("keydown", stopHotkeys);
    modal.addEventListener("keyup", stopHotkeys);
    modal.addEventListener("keypress", stopHotkeys);

    if (!state.docKeyHandlerBound) {
      state.docKeyHandlerBound = true;
      document.addEventListener("keydown", (e) => {
        if (!state.overlay || state.overlay.classList.contains("hidden")) return;
        if (state.overlay.contains(e.target)) return;
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          window.__PEAR_SETTINGS__.close();
        } else if (e.key === "/" && state.activeTab === "plugins" && !e.ctrlKey && !e.altKey && !e.metaKey) {
          e.preventDefault();
          e.stopPropagation();
          const sIn = state.overlay.querySelector(".pear-search-input");
          if (sIn) sIn.focus();
        } else if (!e.ctrlKey && !e.altKey && !e.metaKey) {
          handleScrollKey(e, true);
          e.stopPropagation();
        }
      }, true);
    }

    // Left Navigation Rail
    const rail = el("aside", "pear-rail");
    const brand = el("div", "pear-brand");
    brand.appendChild(createBrandLogoSvg("pear-brand-icon"));
    const brandText = el("div", "pear-brand-text");
    brandText.appendChild(el("span", "pear-brand-name", "RipePear"));
    brandText.appendChild(el("span", "pear-brand-ver", "v" + ((state.bootstrap && state.bootstrap.version) || "0.6.2")));
    brand.appendChild(brandText);
    rail.appendChild(brand);

    const navGroup = el("div", "pear-rail-group");
    for (const [id, label, iconPaths] of [
      ["plugins", t("settings.plugins", L("Плагины", "Plugins")), ICONS.plugins],
      ["options", t("settings.options", L("Опции", "Options")), ICONS.options],
      ["themes", t("settings.themes", L("Темы CSS", "CSS Themes")), ICONS.themes],
      ["about", t("settings.about", L("Статус", "Status")), ICONS.about],
    ]) {
      const tBtn = el("button", "pear-tab");
      tBtn.type = "button";
      tBtn.setAttribute("data-tab", id);
      const lead = el("span", "pear-tab-lead");
      lead.appendChild(createSvgIcon(iconPaths, "pear-nav-svg"));
      lead.appendChild(el("span", "pear-tab-lbl", label));
      tBtn.appendChild(lead);
      tBtn.addEventListener("click", () => {
        state.activeTab = id;
        renderBody(true);
      });
      navGroup.appendChild(tBtn);
    }
    rail.appendChild(navGroup);
    rail.appendChild(el("div", "pear-rail-divider"));

    const catGroup = el("div", "pear-rail-group");
    catGroup.appendChild(el("div", "pear-rail-heading", t("settings.categories", L("Категории", "Categories"))));
    for (const [catId, label] of [
      ["all", t("settings.all_categories", L("Все", "All"))],
      ["enabled", t("settings.enabled_only", L("Включённые", "Enabled"))],
      ["core-ui", t("settings.cat_core_ui", L("Интерфейс", "Core & UI"))],
      ["audio-playback", t("settings.cat_audio", L("Звук и плеер", "Audio & Playback"))],
      ["integrations", t("settings.cat_integrations", L("Интеграции", "Integrations"))],
      ["privacy-performance", t("settings.cat_privacy", L("Приватность", "Privacy & Perf"))],
    ]) {
      const cBtn = el("button", "pear-cat-btn");
      cBtn.type = "button";
      cBtn.setAttribute("data-cat", catId);
      cBtn.appendChild(el("span", "pear-cat-lbl", label));
      cBtn.appendChild(el("span", "pear-cat-count", "0"));
      cBtn.addEventListener("click", () => {
        state.activeTab = "plugins";
        state.category = catId;
        renderBody(true);
      });
      catGroup.appendChild(cBtn);
    }
    rail.appendChild(catGroup);

    // Main Workspace
    const main = el("div", "pear-main");
    const header = el("div", "pear-modal-header");
    const titleWrap = el("div", "pear-modal-title");
    titleWrap.appendChild(el("span", "pear-header-title", t("settings.plugins", L("Плагины", "Plugins"))));
    titleWrap.appendChild(el("span", "pear-header-count", ""));

    const headerRight = el("div", "pear-header-right");
    const searchWrap = el("div", "pear-search-wrap");
    searchWrap.appendChild(createSvgIcon(ICONS.search, "pear-search-icon"));
    const searchInput = el("input", "pear-search-input");
    searchInput.placeholder = t("settings.search_placeholder", L("Поиск плагинов...", "Search plugins..."));
    searchInput.setAttribute("aria-label", searchInput.placeholder);
    searchInput.value = state.search;
    searchInput.addEventListener("input", () => {
      state.search = searchInput.value;
      renderBody(true);
    });
    const clearSearchBtn = el("button", "pear-search-clear", "×");
    clearSearchBtn.type = "button";
    clearSearchBtn.setAttribute("aria-label", L("Очистить поиск", "Clear search"));
    clearSearchBtn.addEventListener("click", () => {
      state.search = "";
      searchInput.value = "";
      renderBody(true);
      searchInput.focus();
    });
    const kbdHint = el("span", "pear-search-kbd", "/");
    searchWrap.appendChild(searchInput);
    searchWrap.appendChild(clearSearchBtn);
    searchWrap.appendChild(kbdHint);

    const closeBtn = el("button", "pear-close-btn");
    closeBtn.type = "button";
    closeBtn.setAttribute("aria-label", L("Закрыть настройки", "Close settings"));
    closeBtn.appendChild(createSvgIcon(ICONS.close, "pear-nav-svg"));
    closeBtn.addEventListener("click", () => window.__PEAR_SETTINGS__.close());

    headerRight.appendChild(searchWrap);
    headerRight.appendChild(closeBtn);
    header.appendChild(titleWrap);
    header.appendChild(headerRight);

    const body = el("div", "pear-modal-body");
    body.tabIndex = -1;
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
      state.lastLang = bootstrap && bootstrap.lang;
    },
    open() {
      if (typeof window.__PEAR_CLOSE_POPOVER__ === "function") {
        window.__PEAR_CLOSE_POPOVER__();
      }
      const rtStatus = getRuntimeStatus();
      if (rtStatus.miniPlayerActive) sendIpc({ type: "setMiniPlayer", enabled: false });
      if (rtStatus.pipModeActive) sendIpc({ type: "setPipMode", enabled: false });
      state.cachedAudioDevices = null;
      if (!state.overlay || state.overlay.classList.contains("hidden")) {
        state.lastFocused = document.activeElement;
      }
      ensureModal();
      if (!state.overlay) return;
      renderBody(true);
      if (state.activeTab === "plugins" && state.expandedPlugins.has("local-history")) {
        sendIpc({ type: "requestHistory", query: state.histQuery || "", limit: 80 });
      }
      state.overlay.classList.remove("hidden");
      const navSettingsBtn = document.getElementById("pear-open-settings-btn");
      if (navSettingsBtn) navSettingsBtn.classList.add("is-open");
      const focusTarget = state.overlay.querySelector(".pear-modal-body") || state.overlay.querySelector(".pear-modal");
      if (focusTarget && typeof focusTarget.focus === "function") {
        focusTarget.focus({ preventScroll: true });
      }
    },
    close() {
      if (state.eqTimer) {
        const flush = state.eqFlushFn;
        clearTimeout(state.eqTimer);
        state.eqTimer = null;
        state.eqFlushFn = null;
        if (typeof flush === "function") flush();
      }
      if (state.histTimer) {
        clearTimeout(state.histTimer);
        state.histTimer = null;
      }
      if (state.overlay) {
        state.overlay.classList.add("hidden");
        const body = state.overlay.querySelector(".pear-modal-body");
        if (body) clearChildren(body);
      }
      const navSettingsBtn = document.getElementById("pear-open-settings-btn");
      if (navSettingsBtn) navSettingsBtn.classList.remove("is-open");
      state.cachedAudioDevices = null;
      if (state.lastFocused && typeof state.lastFocused.focus === "function" && state.lastFocused.isConnected) {
        try { state.lastFocused.focus({ preventScroll: true }); } catch (_) {}
      }
      state.lastFocused = null;
    },
    refresh(nextBootstrap, force) {
      let langChanged = false;
      if (nextBootstrap && typeof nextBootstrap === "object") {
        if (nextBootstrap.lang && nextBootstrap.lang !== state.lastLang) {
          langChanged = true;
          state.lastLang = nextBootstrap.lang;
        }
        state.bootstrap = nextBootstrap;
      }
      if (state.overlay && !state.overlay.classList.contains("hidden")) {
        const active = document.activeElement;
        if (
          !force &&
          !langChanged &&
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
          ? L("Ошибка сервера: ", "Server error: ") + apiSt.error
          : (apiSt.boundAddr ? L("Слушает http://", "Listening on http://") + apiSt.boundAddr : L("API-сервер остановлен", "API server stopped"));
      }
      const mcpBanner = document.getElementById("pear-mcp-status-banner");
      if (mcpBanner && runtimeStatus && runtimeStatus.mcpServer) {
        const mcpSt = runtimeStatus.mcpServer;
        mcpBanner.className = "pear-status-banner " + (mcpSt.error ? "pear-status-banner--error" : "pear-status-banner--ok");
        mcpBanner.textContent = mcpSt.error
          ? L("Ошибка MCP-сервера: ", "MCP Server error: ") + mcpSt.error
          : (mcpSt.boundAddr ? L("Слушает http://", "Listening on http://") + mcpSt.boundAddr + "/mcp" : L("MCP-сервер остановлен", "MCP server stopped"));
      }
      const scBanner = document.getElementById("pear-shortcut-errors");
      if (scBanner && runtimeStatus && Array.isArray(runtimeStatus.shortcutErrors)) {
        const errs = runtimeStatus.shortcutErrors;
        if (errs.length) {
          scBanner.style.display = "";
          scBanner.textContent = errs.map((e) => `${e.action} (${e.accelerator}): ${e.reason}`).join("; ");
        } else {
          scBanner.style.display = "none";
          scBanner.textContent = "";
        }
      }
      const scrobBanner = document.getElementById("pear-scrobble-status");
      if (scrobBanner && runtimeStatus && "lastScrobble" in runtimeStatus) {
        const ls = runtimeStatus.lastScrobble;
        if (ls && ls.message) {
          scrobBanner.style.display = "";
          scrobBanner.className = "pear-status-banner " + (ls.ok ? "pear-status-banner--ok" : "pear-status-banner--error");
          scrobBanner.textContent = L("Последний скроббл: ", "Last scrobble: ") + ls.message;
        } else {
          scrobBanner.style.display = "none";
          scrobBanner.textContent = "";
        }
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
