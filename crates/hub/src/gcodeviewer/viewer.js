// OctoPrint's G-code viewer glue, ported to plain JS (#113 step 3; owner 2026-12-12 "B"): OctoPrint 2.0.2
// (38fd876) `plugins/gcodeviewer/static/js/gcodeviewer.js` (AGPLv3), function by function, each naming
// its source lines. Knockout's observables are plain values here and its bindings DOM handlers; what the
// page shows is the tab template's (`templates/gcodeviewer_tab.jinja2`), in our markup. Not ported:
// the printer profile subscriptions (`:175-251`; the bed comes once, from the page), the bootstrap
// sliders (range inputs instead), the settings tab, `skipUntilThis` (default None, `__init__.py`).
"use strict";
(function () {
  const root = document.querySelector("[data-gcode-viewer]");
  if (!root) return;
  const $ = (sel) => root.querySelector(sel);
  const config = JSON.parse(root.dataset.gcodeViewer);

  // `__init__.py` get_settings_defaults (2.0.2): sizeThreshold, mobileSizeThreshold, alwaysCompress,
  // compressionSizeThreshold.
  const settings = {
    sizeThreshold: 20 * 1024 * 1024,
    mobileSizeThreshold: 2 * 1024 * 1024,
    alwaysCompress: false,
    compressionSizeThreshold: 200 * 1024 * 1024,
  };
  // OctoPrint.coreui.browser (`static/js/app/main.js`, ua-parser): chrome and mobile.
  const chrome = /Chrome\//.test(navigator.userAgent) && !/Edg\//.test(navigator.userAgent);
  const mobile = /Mobi|Android/i.test(navigator.userAgent);

  // :59-84, the options and their defaults.
  const defaults = {
    renderer_centerModel: false, renderer_centerViewport: false, renderer_zoomOnModel: false,
    renderer_showMoves: true, renderer_showRetracts: true, renderer_showPrinthead: true,
    renderer_showSegmentStarts: false, renderer_showDebugArcs: false, renderer_chromeArcFix: chrome,
    renderer_showBoundingBox: false, renderer_showLayerBoundingBox: false, renderer_showFullSize: false,
    renderer_extrusionWidthEnabled: false, renderer_extrusionWidth: 2, renderer_showNext: false,
    renderer_showCurrent: false, renderer_showPrevious: false, renderer_syncProgress: true,
    reader_hideEmptyLayers: true, reader_ignoreOutsideBed: true, reader_forceCompression: false,
  };
  const o = Object.assign({}, defaults);
  const reader = new Set(["reader_hideEmptyLayers", "reader_ignoreOutsideBed", "reader_forceCompression"]);

  let status = "idle";
  let enabled = false;
  let enableReload = false;
  let waitForApproval = false;
  let currentlyPrinting = false;
  let currentLayer, currentCommand, maxLayer;
  let cached = {}, loaded = {}, selected = {};

  const layerSlider = $("[data-layer]");
  const commandFrom = $("[data-command-from]");
  const commandTo = $("[data-command-to]");

  // OctoPrint's helpers (`static/js/app/helpers.js`): formatSize :419-430, formatDuration :467-479.
  const formatSize = (bytes) => {
    if (bytes === undefined || !Number.isFinite(bytes)) return "-";
    const units = ["B", "KB", "MB", "GB"];
    for (const unit of units) {
      if (bytes < 1024) return bytes.toFixed(1) + unit;
      bytes /= 1024;
    }
    return bytes.toFixed(1) + "TB";
  };
  const pad = (n) => String(Math.floor(n)).padStart(2, "0");
  const formatDuration = (seconds) => {
    if (!seconds) return "-";
    if (seconds < 1) return "00:00:00";
    return `${pad(seconds / 3600)}:${pad((seconds % 3600) / 60)}:${pad(seconds % 60)}`;
  };
  // formatFuzzyPrintTime :495-614, with moment.duration's parts.
  const formatFuzzyPrintTime = (total) => {
    if (!total || total < 1) return "-";
    let days = Math.floor(total / 86400), hours = Math.floor((total % 86400) / 3600);
    let minutes = Math.floor((total % 3600) / 60);
    const seconds = Math.floor(total % 60);
    const s = (n, one, many) => (n === 1 ? one : many).replace("%d", n);
    if (days >= 1) {
      if (hours >= 16) return s(days + 1, "%d day", "%d days");
      if (hours >= 8) return `${days}.5 days`;
      return s(days, "%d day", "%d days");
    }
    if (hours >= 1) {
      if (hours < 12) {
        if (minutes < 15) return s(hours, "%d hour", "%d hours");
        if (minutes < 45) return `${hours}.5 hours`;
        return s(hours + 1, "%d hour", "%d hours");
      }
      if (hours === 23 && minutes > 30) return "1 day";
      return `${minutes > 30 ? hours + 1 : hours} hours`;
    }
    if (minutes >= 1) {
      if (minutes < 2) return seconds < 30 ? "a minute" : "2 minutes";
      if (minutes < 30) return `${seconds > 30 ? minutes + 1 : minutes} minutes`;
      if (minutes <= 40) return "40 minutes";
      if (minutes <= 50) return "50 minutes";
      return "1 hour";
    }
    return seconds < 30 ? "a few seconds" : "less than a minute";
  };

  // :94-140 synchronizeOptions.
  function synchronizeOptions() {
    GCODE.ui.updateOptions({
      renderer: {
        moveModel: o.renderer_centerModel,
        centerViewport: o.renderer_centerViewport,
        showMoves: o.renderer_showMoves,
        showRetracts: o.renderer_showRetracts,
        showHead: o.renderer_showPrinthead,
        showSegmentStarts: o.renderer_showSegmentStarts,
        showDebugArcs: o.renderer_showDebugArcs,
        chromeArcFix: o.renderer_chromeArcFix,
        showBoundingBox: o.renderer_showBoundingBox,
        showLayerBoundingBox: o.renderer_showLayerBoundingBox,
        showFullSize: o.renderer_showFullSize,
        extrusionWidth: o.renderer_extrusionWidthEnabled ? o.renderer_extrusionWidth : 1,
        showNextLayer: o.renderer_showNext,
        showCurrentLayer: o.renderer_showCurrent,
        showPreviousLayer: o.renderer_showPrevious,
        zoomInOnModel: o.renderer_zoomOnModel,
        onInternalOptionChange: onInternalRendererOptionChange,
      },
      reader: {
        purgeEmptyLayers: o.reader_hideEmptyLayers,
        ignoreOutsideBed: o.reader_ignoreOutsideBed,
        alwaysCompress: settings.alwaysCompress,
        compressionSizeThreshold: settings.compressionSizeThreshold,
        forceCompression: o.reader_forceCompression,
      },
    });
  }
  // :142-150 rendererOptionUpdated, readerOptionUpdated (with :86-92 synchronizeOptionsAndReload).
  function optionUpdated(key) {
    synchronizeOptions();
    if (reader.has(key)) reload();
    toLocalStorage();
  }
  // Knockout's `subscribe` fires only on a change (`:153-173`).
  function set(key, value) {
    if (o[key] === value) return;
    o[key] = value;
    const box = root.querySelector(`[data-option="${key}"]`);
    if (box) box.checked = value;
    if (key !== "renderer_syncProgress") optionUpdated(key);
  }

  // :357-416 initialize; the bed is the machine's profile, given by the page (`_retrieveBedDimensions`).
  function initialize() {
    const initResult = GCODE.ui.init({
      container: "#gcode_canvas",
      onProgress,
      onModelLoaded,
      onLayerSelected,
      onFileLoaded,
      onFileLoadingError,
      bed: config.bed || undefined,
      toolOffsets: [],
      invertAxes: {x: false, y: false},
      bedZ: 0.0,
    });
    if (!initResult) {
      console.log("Could not initialize GCODE viewer component");
      return;
    }
    synchronizeOptions();
    enabled = true;
    fromLocalStorage();
  }

  // :418-425 reset; :427-429 resetViewport; :456-458 clear.
  function reset() {
    setReload(false);
    loaded = {};
    clear();
  }
  const resetViewport = () => GCODE.ui.resetViewport();
  const clear = () => GCODE.ui.clear();
  // :431-454 resetOptions.
  function resetOptions() {
    for (const key of Object.keys(defaults)) set(key, defaults[key]);
  }

  // :512-566 loadFile: the hub's file id stands for (storage, path); its url is `files/{id}/gcode`.
  function loadFile(file, force) {
    setReload(false);
    if (
      status === "idle" &&
      (force || cached.id !== file.id || cached.date !== file.date || cached.size !== file.size)
    ) {
      status = "request";
      cached = Object.assign({}, file);
      GCODE.renderer.clear();
      onProgress("parsing");
      GCODE.gCodeReader.loadFile({
        url: new URL(config.base + "files/" + encodeURIComponent(file.id) + "/gcode", location.href).href,
        storage: "local",
        path: file.id,
        size: file.size,
        skipUntil: undefined,
      });
      layerSlider.disabled = true;
      commandFrom.disabled = commandTo.disabled = true;
    }
  }
  // :568-575 _onFileLoaded; :577-585 _onFileLoadingError.
  function onFileLoaded() {
    loaded = Object.assign({}, cached);
    status = "idle";
    setReload(true);
  }
  function onFileLoadingError() {
    cached = {};
    status = "idle";
    setReload(true);
  }
  // :587-596 reload.
  function reload() {
    if (!enableReload) return;
    loadFile(loaded, true);
  }
  function setReload(on) {
    enableReload = on;
    $("[data-reload]").disabled = !on;
  }

  // :606-619 _renderPercentage.
  function renderPercentage(percentage) {
    const cmdIndex = GCODE.gCodeReader.getCmdIndexForPercentage(percentage);
    if (!cmdIndex) return;
    GCODE.renderer.render(cmdIndex.layer, 0, cmdIndex.cmd);
    GCODE.ui.updateLayerInfo(cmdIndex.layer);
    layerSlider.value = cmdIndex.layer;
    currentLayer = cmdIndex.layer;
    commandFrom.value = 0;
    commandTo.value = cmdIndex.cmd;
  }

  // :621-711 _processData, fed by the page: `{file: {id, date, size} | null, printing, filepos}`.
  function processData(data) {
    if (!data.file || (!data.file.id && loaded.id)) {
      showApproval(false);
      loaded = {};
      selected = {};
      clear();
      return;
    }
    if (!enabled) return;
    currentlyPrinting = !!data.printing;
    if (loaded.id && loaded.id === data.file.id && loaded.date === data.file.date && loaded.size === data.file.size) {
      if (!document.hidden && currentlyPrinting && o.renderer_syncProgress && !waitForApproval && data.filepos != null) {
        renderPercentage((data.filepos * 100.0) / loaded.size);
      }
    } else {
      if (status === "idle") clear();
      if (
        data.file.id &&
        status !== "request" &&
        (!waitForApproval || selected.id !== data.file.id || selected.date !== data.file.date || selected.size !== data.file.size)
      ) {
        selected = Object.assign({}, data.file);
        if (data.file.size > settings.sizeThreshold || (mobile && data.file.size > settings.mobileSizeThreshold)) {
          showApproval(true);
          loaded = {};
        } else {
          showApproval(false);
          loadFile(data.file);
        }
      }
    }
  }
  // :713-717 onEventPrintDone.
  function printDone() {
    if (o.renderer_syncProgress && !waitForApproval) renderPercentage(100.0);
  }
  // :719-727 approveLargeFile.
  function approveLargeFile() {
    showApproval(false);
    loadFile(selected);
  }
  function showApproval(on) {
    waitForApproval = on;
    $("[data-viewer]").hidden = on;
    $("[data-approval]").hidden = !on;
    if (on) {
      $("[data-approval-name]").textContent = config.name;
      $("[data-approval-size]").textContent = formatSize(selected.size);
    }
  }

  // :729-733 _onProgress, and the template's progress bar and `ui_progress_text` (:16-42).
  function onProgress(type, percentage) {
    const p = percentage === undefined ? 100 : percentage;
    const bar = $("[data-progress]");
    bar.value = p;
    bar.classList.toggle("busy", percentage === undefined);
    $("[data-progress-text]").textContent =
      type === "parsing" ? `Parsing... (${p.toFixed(0)}%)` :
      type === "analyzing" ? `Analyzing... (${p.toFixed(0)}%)` :
      type === "done" ? "Ready!" : "";
  }

  // :735-789 _onModelLoaded.
  function onModelLoaded(model) {
    if (!model) {
      $("[data-model-info]").innerHTML = "";
      layerSlider.disabled = true;
      layerSlider.max = 1;
      layerSlider.value = 0;
      layerButtons(false, false, false);
      currentLayer = 0;
      maxLayer = 0;
    } else {
      $("[data-model-info]").innerHTML = [
        `Model size: ${model.width.toFixed(2)}mm &times; ${model.depth.toFixed(2)}mm &times; ${model.height.toFixed(2)}mm`,
        `Estimated layer height: ${model.layerHeight.toFixed(2)}mm`,
        `Estimated total print time: ${formatFuzzyPrintTime(model.printTime)}`,
        `Layers with extrusion: ${model.layersPrinted.toFixed(0)}`,
      ].join("<br>");
      maxLayer = model.layersActive - 1;
      layerSlider.disabled = false;
      layerSlider.max = maxLayer;
      layerSlider.value = 0;
      layerButtons(true, false, maxLayer > 0);
    }
  }
  // :791-850 _onLayerSelected.
  function onLayerSelected(layer) {
    if (!layer) {
      $("[data-layer-info]").innerHTML = "";
      commandFrom.disabled = commandTo.disabled = true;
      commandFrom.max = commandTo.max = 1;
      commandFrom.value = 0;
      commandTo.value = 1;
      layerButtons(layerSelection, false, false);
      currentCommand = [0, 1];
    } else {
      const out = [`Layer number: ${layer.number + 1}`, `Layer height (mm): ${layer.height}`, `GCODE commands: ${layer.commands}`];
      if (layer.filament !== undefined) {
        if (layer.filament.length === 1) {
          out.push(`Filament: ${layer.filament[0].toFixed(2)}mm`);
        } else {
          layer.filament.forEach((f, i) => {
            if (f !== undefined) out.push(`Filament (Tool ${i}): ${f.toFixed(2)}mm`);
          });
        }
      }
      out.push(`Estimated print time: ${formatDuration(layer.printTime)}`);
      $("[data-layer-info]").innerHTML = out.join("<br>");
      commandFrom.disabled = commandTo.disabled = false;
      commandFrom.max = commandTo.max = layer.commands - 1;
      commandFrom.value = 0;
      commandTo.value = layer.commands - 1;
      layerButtons(layerSelection, layer.number > 0, layer.number < maxLayer);
    }
  }
  let layerSelection = false;
  function layerButtons(selection, down, up) {
    layerSelection = selection;
    $("[data-layer-down]").disabled = !(selection && down);
    $("[data-layer-up]").disabled = !(selection && up);
  }

  // :852-874 _onInternalRendererOptionChange.
  function onInternalRendererOptionChange(options) {
    if (!options) return;
    for (const opt of Object.keys(options)) {
      if (opt === "zoomInOnModel" && options[opt] !== o.renderer_zoomOnModel) set("renderer_zoomOnModel", false);
      else if (opt === "centerViewport" && options[opt] !== o.renderer_centerViewport) set("renderer_centerViewport", false);
      else if (opt === "moveModel" && options[opt] !== o.renderer_centerModel) set("renderer_centerModel", false);
    }
  }

  // :876-885 changeLayer.
  function changeLayer(value) {
    if (currentlyPrinting && o.renderer_syncProgress) set("renderer_syncProgress", false);
    if (currentLayer !== undefined && currentLayer === value) return;
    currentLayer = value;
    GCODE.ui.changeSelectedLayer(value);
  }
  // :895-918 onKeyDown (`feature_keyboardControl` default True, `schema/config/feature.py:22`).
  function onKeyDown(event) {
    let value = currentLayer;
    switch (event.which) {
      case 33: value = value + 10; break;
      case 34: value = value - 10; break;
      case 38: value = value + 1; break;
      case 40: value = value - 1; break;
      default: return;
    }
    event.preventDefault();
    shiftLayer(value);
  }
  // :920-938 changeCommandRange.
  function changeCommandRange() {
    if (currentlyPrinting && o.renderer_syncProgress) set("renderer_syncProgress", false);
    const tuple = [Number(commandFrom.value), Number(commandTo.value)];
    if (currentCommand !== undefined && currentCommand[0] === tuple[0] && currentCommand[1] === tuple[1]) return;
    currentCommand = tuple;
    GCODE.ui.changeSelectedCommands(Number(layerSlider.value), tuple[0], tuple[1]);
  }
  // :960-989 shiftLayer, incrementLayer, decrementLayer (the slider clamps to its range).
  function shiftLayer(value) {
    if (value !== currentLayer) {
      layerSlider.value = value;
      changeLayer(Number(layerSlider.value));
    }
  }

  // :991-1046 _toLocalStorage, _fromLocalStorage, the same key and names.
  const optionsLocalStorageKey = "core.gcodeviewer.options";
  const stored = {
    centerViewPort: "renderer_centerViewport", zoomOnModel: "renderer_zoomOnModel", showMoves: "renderer_showMoves",
    showRetracts: "renderer_showRetracts", showPrinthead: "renderer_showPrinthead",
    showSegmentStarts: "renderer_showSegmentStarts", showDebugArcs: "renderer_showDebugArcs",
    chromeArcFix: "renderer_chromeArcFix", showPrevious: "renderer_showPrevious", showCurrent: "renderer_showCurrent",
    showNext: "renderer_showNext", showFullsize: "renderer_showFullSize", showBoundingBox: "renderer_showBoundingBox",
    showLayerBoundingBox: "renderer_showLayerBoundingBox", hideEmptyLayers: "reader_hideEmptyLayers",
  };
  let restoring = false;
  function toLocalStorage() {
    if (restoring) return;
    const out = {};
    for (const [name, key] of Object.entries(stored)) out[name] = o[key];
    try { localStorage[optionsLocalStorageKey] = JSON.stringify(out); } catch { /* not kept */ }
  }
  function fromLocalStorage() {
    restoring = true;
    resetOptions();
    let current = {};
    try { current = JSON.parse(localStorage[optionsLocalStorageKey] || "{}"); } catch { current = {}; }
    for (const [name, key] of Object.entries(stored)) {
      if (current[name] !== undefined) set(key, current[name]);
    }
    restoring = false;
  }

  // The template's bindings.
  root.querySelectorAll("[data-option]").forEach((box) => {
    box.checked = o[box.dataset.option];
    box.addEventListener("change", () => set(box.dataset.option, box.checked));
  });
  layerSlider.addEventListener("input", () => changeLayer(Number(layerSlider.value)));
  commandFrom.addEventListener("input", changeCommandRange);
  commandTo.addEventListener("input", changeCommandRange);
  $("[data-layer-up]").addEventListener("click", () => shiftLayer(Number(layerSlider.value) + 1));
  $("[data-layer-down]").addEventListener("click", () => shiftLayer(Number(layerSlider.value) - 1));
  $("[data-reload]").addEventListener("click", reload);
  $("[data-reset-viewport]").addEventListener("click", resetViewport);
  $("[data-reset-options]").addEventListener("click", resetOptions);
  $("[data-approve]").addEventListener("click", approveLargeFile);
  const canvas = $("#canvas_container");
  canvas.addEventListener("keydown", onKeyDown);
  canvas.addEventListener("mouseover", () => canvas.focus());
  canvas.addEventListener("mouseout", () => canvas.blur());
  // :500-510 _configureContainerElement: no page scroll on a middle-button drag.
  $("#gcode_canvas").addEventListener("mousedown", (event) => { if (event.button === 1) event.preventDefault(); });

  // What feeds it: the page's file, and, on a machine page, the print's place (`window.postMessage`
  // from the parent page, as OctoPrint's `fromCurrentData` and `onEventPrintDone`).
  // Ours: the canvas as large as the frame allows (the CSS `--canvas`), set as its size before the
  // renderer reads it (`renderer.js` startCanvas), as the template's fixed 568 is; the mouse maths stays its own.
  const canvasElement = document.getElementById("gcode_canvas");
  // A frame laid out while hidden measures 0, which makes the renderer's scale negative (renderer.js
  // applyInversion: `(canvas.width - 10) / bedWidth`); then the template's 568 stands.
  canvasElement.width = canvasElement.height = Math.floor(canvasElement.getBoundingClientRect().width) || 568;
  initialize();
  const file = {id: config.id, date: config.date, size: config.size};
  processData({file, printing: false});
  window.addEventListener("message", (event) => {
    if (event.origin !== location.origin || !event.data || event.data.gcodeViewer !== true) return;
    if (event.data.done) printDone();
    else processData({file, printing: event.data.printing, filepos: event.data.filepos});
  });
})();
