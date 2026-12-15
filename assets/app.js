(function () {
  "use strict";

  const root = document.documentElement;
  const store = window.localStorage;

  // ---------------------------------------------------------------- theme
  const themeKey = "rebuild:theme";
  const savedTheme = store.getItem(themeKey);
  if (savedTheme) root.dataset.theme = savedTheme;
  const themeBtn = document.getElementById("theme-toggle");
  if (themeBtn) {
    themeBtn.addEventListener("click", () => {
      const next = root.dataset.theme === "light" ? "dark" : "light";
      root.dataset.theme = next;
      store.setItem(themeKey, next);
    });
  }

  // ------------------------------------------------------------ main tabs
  const mainTabs = Array.from(document.querySelectorAll("[data-main-tab]"));
  const mainPanels = Array.from(document.querySelectorAll("[data-main-panel]"));
  function showMain(name) {
    mainTabs.forEach((t) => t.classList.toggle("active", t.dataset.mainTab === name));
    mainPanels.forEach((p) => {
      p.hidden = p.dataset.mainPanel !== name;
    });
  }
  mainTabs.forEach((t) => t.addEventListener("click", () => showMain(t.dataset.mainTab)));

  document.querySelectorAll("[data-goto]").forEach((link) => {
    link.addEventListener("click", (event) => {
      const target = link.getAttribute("href");
      if (!target || target.charAt(0) !== "#") return;
      event.preventDefault();
      showMain(link.dataset.goto);
      const el = document.querySelector(target);
      if (el) el.scrollIntoView({ behavior: "smooth", block: "start" });
      history.replaceState(null, "", target);
    });
  });

  // ------------------------------------------------------------ step tabs
  document.querySelectorAll(".step").forEach((step) => {
    const tabs = Array.from(step.querySelectorAll(".step-tab"));
    const panels = Array.from(step.querySelectorAll(".step-panel"));
    tabs.forEach((tab) => {
      tab.addEventListener("click", () => {
        tabs.forEach((t) => t.classList.toggle("active", t === tab));
        panels.forEach((p) => p.classList.toggle("active", p.dataset.panel === tab.dataset.tab));
      });
    });
  });

  // --------------------------------------------------- checkboxes/progress
  const guideId = document.body.dataset.guideId || "guide";
  const boxes = Array.from(document.querySelectorAll("input[data-check]"));
  const bar = document.getElementById("progress-bar");
  const label = document.getElementById("progress-label");

  function refreshProgress() {
    const done = boxes.filter((b) => b.checked).length;
    const pct = boxes.length ? Math.round((done / boxes.length) * 100) : 0;
    if (bar) bar.style.width = pct + "%";
    if (label) label.textContent = pct + "%";
    boxes.forEach((box) => {
      const nav = document.querySelector('.nav-step[href="#' + box.dataset.check + '"]');
      if (nav) nav.classList.toggle("done", box.checked);
    });
  }

  boxes.forEach((box) => {
    box.checked = store.getItem(guideId + ":" + box.dataset.check) === "1";
    box.addEventListener("change", () => {
      store.setItem(guideId + ":" + box.dataset.check, box.checked ? "1" : "0");
      refreshProgress();
    });
  });
  refreshProgress();

  // ------------------------------------------------- export/import progress
  const exportBtn = document.getElementById("export-progress");
  const importBtn = document.getElementById("import-progress");
  const importFile = document.getElementById("import-file");

  if (exportBtn) {
    exportBtn.addEventListener("click", () => {
      const done = boxes.filter((b) => b.checked).map((b) => b.dataset.check);
      const payload = {
        guide: guideId,
        exported: new Date().toISOString(),
        done: done,
      };
      const blob = new Blob([JSON.stringify(payload, null, 2)], {
        type: "application/json",
      });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = "rebuild-progress-" + guideId + ".json";
      document.body.appendChild(link);
      link.click();
      link.remove();
      URL.revokeObjectURL(url);
    });
  }

  if (importBtn && importFile) {
    importBtn.addEventListener("click", () => importFile.click());
    importFile.addEventListener("change", async () => {
      const file = importFile.files && importFile.files[0];
      if (!file) return;
      try {
        const data = JSON.parse(await file.text());
        const done = new Set(Array.isArray(data.done) ? data.done : []);
        boxes.forEach((box) => {
          box.checked = done.has(box.dataset.check);
          store.setItem(
            guideId + ":" + box.dataset.check,
            box.checked ? "1" : "0"
          );
        });
        refreshProgress();
      } catch (err) {
        alert("Could not read that progress file.");
      }
      importFile.value = "";
    });
  }

  const printBtn = document.getElementById("print-guide");
  if (printBtn) printBtn.addEventListener("click", () => window.print());

  // ----------------------------------------------------------- copy code
  document.querySelectorAll("pre").forEach((pre) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "copy-btn";
    btn.textContent = "Copy";
    btn.addEventListener("click", async () => {
      const code = pre.querySelector("code");
      const text = code ? code.innerText : pre.innerText;
      try {
        await navigator.clipboard.writeText(text);
        btn.textContent = "Copied";
      } catch (err) {
        btn.textContent = "Failed";
      }
      setTimeout(() => {
        btn.textContent = "Copy";
      }, 1500);
    });
    pre.appendChild(btn);
  });

  // -------------------------------------------------------- sidebar search
  const search = document.getElementById("step-search");
  if (search) {
    search.addEventListener("input", () => {
      const q = search.value.toLowerCase();
      document.querySelectorAll(".nav-step").forEach((link) => {
        link.style.display = link.textContent.toLowerCase().indexOf(q) !== -1 ? "" : "none";
      });
    });
  }
})();
