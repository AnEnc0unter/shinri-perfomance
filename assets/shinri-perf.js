(() => {
  if (window.__shinriPerfInit) return;
  window.__shinriPerfInit = true;

  const DEFAULTS = {
    netFix: true,
    fpsFix: true,
    highPriority: true,
    ingameHud: true,
    reduceHubFx: true,
    autoTrimOnHide: true,
    blockAutoUpdate: true,
    customArgs: ""
  };

  const EXTRA_FLAGS = [
    "+fps_max 0",
    "+r_3dsky 0",
    "+mat_specular 0",
    "-windowed",
    "-noborder"
  ];

  let cfg = { ...DEFAULTS };
  let isVisible = true;
  let sysTimer = null;
  let barEl = null;
  let modalEl = null;
  let diagData = null;

  function applyDomClasses() {
    document.documentElement.classList.toggle("sp-reduce-fx", !!cfg.reduceHubFx);
  }

  async function loadConfig() {
    try {
      const saved = await window.electron?.invoke("sp:getConfig");
      if (saved && typeof saved === "object") {
        cfg = { ...DEFAULTS, ...saved };
      }
    } catch {}
    applyDomClasses();
  }

  function saveConfig() {
    applyDomClasses();
    window.electron?.invoke("sp:setConfig", cfg).catch(() => {});
  }

  async function refreshBar() {
    if (!isVisible || !barEl) return;
    try {
      const [sys, diag] = await Promise.all([
        window.electron?.invoke("sp:getSysStats"),
        window.electron?.invoke("sp:getNetDiag")
      ]);
      diagData = diag || diagData;
      const ramEl = barEl.querySelector(".sp-stat");
      const netEl = barEl.querySelector(".sp-net");
      if (ramEl && sys) {
        const gmod = sys.gmodPid ? `GMod #${sys.gmodPid}` : "GMod off";
        ramEl.textContent = `RAM ${sys.ramUsedPct}% | ${gmod}`;
      }
      if (netEl && diag) {
        if (diag.vpn?.length) {
          netEl.className = "sp-net warn";
          netEl.textContent = "VPN/TUN";
        } else if (diag.virtualNics?.length) {
          netEl.className = "sp-net warn";
          netEl.textContent = "VirtualNIC";
        } else {
          netEl.className = "sp-net ok";
          netEl.textContent = "Direct";
        }
      }
    } catch {}
  }

  function startTimer() {
    if (sysTimer) clearInterval(sysTimer);
    if (!isVisible) return;
    refreshBar();
    sysTimer = setInterval(refreshBar, 5000);
  }

  function makeToggleRow(title, desc, value, onChange) {
    const label = document.createElement("label");
    label.className = "sp-row";
    const left = document.createElement("div");
    const strong = document.createElement("div");
    strong.textContent = title;
    const sub = document.createElement("small");
    sub.textContent = desc;
    left.appendChild(strong);
    left.appendChild(sub);
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = !!value;
    input.addEventListener("change", () => onChange(input.checked));
    label.appendChild(left);
    label.appendChild(input);
    return label;
  }

  function renderModal() {
    if (!modalEl) return;
    const card = modalEl.querySelector(".sp-card");
    card.innerHTML = "";

    const head = document.createElement("div");
    head.className = "sp-head";
    const title = document.createElement("div");
    title.className = "sp-title";
    title.textContent = "Shinri Performance — Оптимизация FPS, RAM и пинга";
    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "sp-close";
    closeBtn.textContent = "Закрыть";
    closeBtn.addEventListener("click", () => modalEl.classList.remove("open"));
    head.appendChild(title);
    head.appendChild(closeBtn);
    card.appendChild(head);

    const diagBox = document.createElement("div");
    diagBox.className = "sp-diag";
    if (diagData?.vpn?.length) {
      diagBox.classList.add("warn");
      diagBox.textContent =
        `Активен VPN/TUN (${diagData.vpn[0]}). Для стабильного пинга без 0 ms и фризов добавь shinri-trial.exe, 185.71.66.0/24 и 186.246.32.0/24 в direct.`;
    } else if (diagData?.virtualNics?.length) {
      diagBox.classList.add("warn");
      diagBox.textContent =
        `Найден виртуальный адаптер (${diagData.virtualNics[0]}). При одинаковой метрике Windows может направить сокет игры мимо основного LAN.`;
    } else if (diagData) {
      diagBox.classList.add("ok");
      diagBox.textContent = `Сетевой канал: ${diagData.lan?.[0] || "прямое подключение"} (VPN/TUN не обнаружен).`;
    } else {
      diagBox.textContent = "Проверка сетевых интерфейсов…";
    }
    card.appendChild(diagBox);

    const list = document.createElement("div");
    list.className = "sp-list";
    list.appendChild(
      makeToggleRow(
        "Сетевой пресет UDP / анти-0-пинг",
        "+rate 786432, cmdrate/updaterate 66, net_maxroutable 1200, splitpacket 1048576, cl_timeout 60",
        cfg.netFix,
        (v) => {
          cfg.netFix = v;
          saveConfig();
        }
      )
    );
    list.appendChild(
      makeToggleRow(
        "Оптимизация FPS и потоков Garry's Mod",
        "-nojoy -novid, gmod_mcore_test 1, mat_queue_mode 2, r_queued_decals/ropes, studio_queue_mode 1",
        cfg.fpsFix,
        (v) => {
          cfg.fpsFix = v;
          saveConfig();
        }
      )
    );
    list.appendChild(
      makeToggleRow(
        "Высокий приоритет процесса игры",
        "Назначает High приоритет CPU для shinri-trial.exe при запуске",
        cfg.highPriority,
        (v) => {
          cfg.highPriority = v;
          saveConfig();
        }
      )
    );
    list.appendChild(
      makeToggleRow(
        "HUD-оверлей в игре (тест, borderless)",
        "Тонкая плашка RAM / сеть / время в верхнем левом углу окна игры, не трогает античит",
        cfg.ingameHud,
        (v) => {
          cfg.ingameHud = v;
          saveConfig();
        }
      )
    );
    list.appendChild(
      makeToggleRow(
        "Упростить эффекты Shinri Hub (без blur)",
        "Убирает тяжёлые backdrop-filter размытия и снижает нагрузку GPU хаба",
        cfg.reduceHubFx,
        (v) => {
          cfg.reduceHubFx = v;
          saveConfig();
        }
      )
    );
    list.appendChild(
      makeToggleRow(
        "Авто-сброс кэша при сворачивании в трей",
        "Включает background throttling и очищает кэш сессии при скрытии окна",
        cfg.autoTrimOnHide,
        (v) => {
          cfg.autoTrimOnHide = v;
          saveConfig();
        }
      )
    );
    list.appendChild(
      makeToggleRow(
        "Блокировать автообновление Shinri Hub",
        "Не даёт апдейту хаба затереть оптимизационный патч",
        cfg.blockAutoUpdate,
        (v) => {
          cfg.blockAutoUpdate = v;
          saveConfig();
        }
      )
    );
    card.appendChild(list);

    const argsInput = document.createElement("input");
    argsInput.type = "text";
    argsInput.className = "sp-input";
    argsInput.placeholder = "Доп. параметры запуска GMod…";
    argsInput.value = cfg.customArgs || "";
    argsInput.addEventListener("input", () => {
      cfg.customArgs = argsInput.value;
      saveConfig();
    });
    card.appendChild(argsInput);

    const chips = document.createElement("div");
    chips.className = "sp-chips";
    const tokens = new Set((cfg.customArgs || "").trim().split(/\s+/).filter(Boolean));
    for (const flag of EXTRA_FLAGS) {
      const chip = document.createElement("button");
      chip.type = "button";
      chip.className = "sp-chip" + (tokens.has(flag) ? " active" : "");
      chip.textContent = flag;
      chip.addEventListener("click", () => {
        const next = (cfg.customArgs || "").trim().split(/\s+/).filter(Boolean);
        const idx = next.indexOf(flag);
        if (idx >= 0) next.splice(idx, 1);
        else next.push(flag);
        cfg.customArgs = next.join(" ");
        saveConfig();
        renderModal();
      });
      chips.appendChild(chip);
    }
    card.appendChild(chips);

    const actions = document.createElement("div");
    actions.className = "sp-actions";

    const btnTrim = document.createElement("button");
    btnTrim.type = "button";
    btnTrim.className = "sp-btn primary";
    btnTrim.textContent = "Очистить кэш RAM";
    btnTrim.addEventListener("click", async () => {
      await window.electron?.invoke("sp:trimMemory").catch(() => {});
      btnTrim.textContent = "Очищено";
      setTimeout(() => {
        btnTrim.textContent = "Очистить кэш RAM";
      }, 1500);
    });

    const btnCopyRules = document.createElement("button");
    btnCopyRules.type = "button";
    btnCopyRules.className = "sp-btn";
    btnCopyRules.textContent = "Копировать direct-IP для VPN";
    btnCopyRules.addEventListener("click", () => {
      navigator.clipboard
        ?.writeText("shinri-trial.exe\n185.71.66.0/24\n186.246.32.0/24")
        .catch(() => {});
      btnCopyRules.textContent = "Скопировано";
      setTimeout(() => {
        btnCopyRules.textContent = "Копировать direct-IP для VPN";
      }, 1500);
    });

    const btnUpd = document.createElement("button");
    btnUpd.type = "button";
    btnUpd.className = "sp-btn";
    btnUpd.textContent = "Проверить апдейт";
    btnUpd.addEventListener("click", async () => {
      btnUpd.disabled = true;
      btnUpd.textContent = "Проверка…";
      try {
        const res = await window.electron?.invoke("sp:checkHubUpdateNow");
        btnUpd.textContent = res?.updateAvailable ? "Есть апдейт" : "Актуально";
      } catch {
        btnUpd.textContent = "Ошибка";
      }
      setTimeout(() => {
        btnUpd.disabled = false;
        btnUpd.textContent = "Проверить апдейт";
      }, 2000);
    });

    const btnReset = document.createElement("button");
    btnReset.type = "button";
    btnReset.className = "sp-btn";
    btnReset.textContent = "Сброс";
    btnReset.addEventListener("click", () => {
      cfg = { ...DEFAULTS };
      saveConfig();
      renderModal();
    });

    actions.appendChild(btnTrim);
    actions.appendChild(btnCopyRules);
    actions.appendChild(btnUpd);
    actions.appendChild(btnReset);
    card.appendChild(actions);
  }

  function mountUi() {
    if (!document.body || document.getElementById("sp-bar")) return;
    barEl = document.createElement("div");
    barEl.id = "sp-bar";
    const stat = document.createElement("span");
    stat.className = "sp-stat";
    stat.textContent = "RAM —";
    const net = document.createElement("span");
    net.className = "sp-net";
    net.textContent = "NET";
    const btn = document.createElement("button");
    btn.id = "sp-open-btn";
    btn.type = "button";
    btn.textContent = "Perf";
    btn.addEventListener("click", () => {
      modalEl.classList.add("open");
      refreshBar().then(renderModal);
    });
    barEl.appendChild(stat);
    barEl.appendChild(net);
    barEl.appendChild(btn);
    document.body.appendChild(barEl);

    modalEl = document.createElement("div");
    modalEl.id = "sp-modal";
    const card = document.createElement("div");
    card.className = "sp-card";
    modalEl.appendChild(card);
    modalEl.addEventListener("click", (e) => {
      if (e.target === modalEl) modalEl.classList.remove("open");
    });
    document.body.appendChild(modalEl);
  }

  async function init() {
    await loadConfig();
    mountUi();
    if (window.electron?.on) {
      window.electron.on("hubWindowVisible", (vis) => {
        isVisible = !!vis;
        if (isVisible) startTimer();
        else if (sysTimer) {
          clearInterval(sysTimer);
          sysTimer = null;
        }
      });
    }
    try {
      const vis = await window.electron?.invoke("isHubWindowVisible");
      if (typeof vis === "boolean") isVisible = vis;
    } catch {}
    startTimer();
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init, { once: true });
  } else {
    init();
  }
})();
