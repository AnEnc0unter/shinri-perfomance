use crate::asar::AsarArchive;
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MOD_CSS: &[u8] = include_bytes!("../assets/shinri-perf.css");
const MOD_JS: &[u8] = include_bytes!("../assets/shinri-perf.js");

const HTML_HEAD_TARGET: &str = "</head>";
const HTML_HEAD_PATCH: &str = r#"  <link rel="stylesheet" href="./shinri-perf.css">
  <script defer src="./shinri-perf.js"></script>
</head>"#;

const MAIN_HELPERS: &str = r#"var spE=require("electron"),spFs=require("fs"),spPath=require("path"),spOs=require("os"),spCp=require("child_process");
function spConfigPath(){return spPath.join(spE.app.getPath("userData"),"shinri-perf.json")}
function spReadConfig(){
  let fb={netFix:!0,fpsFix:!0,highPriority:!0,ingameHud:!0,reduceHubFx:!0,autoTrimOnHide:!0,blockAutoUpdate:!0,customArgs:""};
  try{
    let fp=spConfigPath();
    if(spFs.existsSync(fp)){
      let parsed=JSON.parse(spFs.readFileSync(fp,"utf8"));
      if(parsed&&typeof parsed=="object")return{...fb,...parsed};
    }
  }catch{}
  return fb;
}
function spWriteConfig(e){
  try{spFs.writeFileSync(spConfigPath(),JSON.stringify(e,null,2),"utf8");return!0}catch{return!1}
}
function spGetMainWin(){
  return spE.BrowserWindow.getAllWindows()[0]||null;
}
function spGetNetDiag(){
  let ifaces=spOs.networkInterfaces(),vpn=[],virtualNics=[],lan=[];
  for(let[name,addrs]of Object.entries(ifaces)){
    let lo=name.toLowerCase();
    for(let a of addrs||[]){
      if(a.family!=="IPv4"||a.internal)continue;
      let item=`${name} (${a.address})`;
      if(/happ|xray|tun|tap|wintun|wireguard|vpn|warp/.test(lo)||a.address.startsWith("172.18.")||a.address.startsWith("172.19."))vpn.push(item);
      else if(/virtualbox|vmware|hyper-v|vethernet/.test(lo)||a.address.startsWith("169.254."))virtualNics.push(item);
      else lan.push(item);
    }
  }
  return{vpn,virtualNics,lan};
}
function spApplyLaunchArgs(args){
  let spCfg=spReadConfig(),
    spNet=spCfg.netFix!==!1?["+rate","786432","+cl_cmdrate","66","+cl_updaterate","66","+net_maxroutable","1200","+net_splitpacket_maxrate","1048576","+cl_resend","2","+cl_timeout","60","+cl_interp_ratio","1","+cl_lagcompensation","1","+cl_pred_optimize","1"]:[],
    spFps=spCfg.fpsFix!==!1?["-nojoy","-novid","+gmod_mcore_test","1","+mat_queue_mode","2","+r_queued_decals","1","+r_queued_ropes","1","+cl_threaded_bone_setup","1","+studio_queue_mode","1","+filesystem_max_stdio_read","64","+mem_min_heapsize","128"]:[],
    spCustom=typeof spCfg.customArgs=="string"?spCfg.customArgs.trim().split(/\s+/).filter(Boolean):[];
  return[...args,...spNet,...spFps,...spCustom];
}
function spBoostPid(pid){
  let spCfg=spReadConfig();
  if(!pid)return;
  if(spCfg.highPriority!==!1){
    try{spCp.execFile("powershell.exe",["-NoProfile","-Command",`(Get-Process -Id ${pid} -ErrorAction SilentlyContinue).PriorityClass = 'High'`],{windowsHide:!0},()=>{})}catch{}
  }
  if(spCfg.ingameHud!==!1){
    try{
      let hudExe=spPath.join(spPath.dirname(spE.app.getAppPath()),"shinri-hud.exe");
      if(spFs.existsSync(hudExe)){
        let child=spCp.spawn(hudExe,["--hud",String(pid)],{detached:!0,stdio:"ignore",windowsHide:!1});
        child.unref();
      }
    }catch{}
  }
}
"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Empty,
    Invalid(String),
    Clean,
    ModInstalled { has_backup: bool },
}

#[derive(Clone, Debug)]
pub struct TargetStatus {
    pub kind: TargetKind,
    pub hub_running: bool,
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut i = open_idx;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else {
            if b == b'\'' || b == b'"' || b == b'`' {
                quote = Some(b);
            } else if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn find_ident_before(s: &str, dot_idx: usize) -> Option<String> {
    let bytes = s.as_bytes();
    let mut i = dot_idx;
    while i > 0 {
        let b = bytes[i - 1];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
            i -= 1;
        } else {
            break;
        }
    }
    if i < dot_idx {
        Some(s[i..dot_idx].to_string())
    } else {
        None
    }
}

fn find_updater_parts(code: &str) -> Option<(usize, String, String)> {
    let auto_idx = code.find("autoUpdater.checkForUpdates")?;
    let search_slice = &code[auto_idx..code.len().min(auto_idx + 1200)];
    let call_off = search_slice.find("()")?;
    let check_name = find_ident_before(search_slice, call_off)?;

    let feed_idx = code.find("autoUpdater.setFeedURL")?;
    let feed_slice = &code[..feed_idx];
    let fn_kw = feed_slice.rfind("function ")?;
    let brace = code[fn_kw..].find('{')? + fn_kw;
    let set_feed_name = code[fn_kw + 9..brace].trim().trim_end_matches("()").to_string();

    let pkg_off = code[auto_idx..].find(".isPackaged&&(")?;
    let abs_pkg = auto_idx + pkg_off;
    let fn_start = code[..abs_pkg].rfind("function ")?;
    let fn_brace = code[fn_start..abs_pkg].find('{')? + fn_start;
    Some((fn_brace + 1, set_feed_name, check_name))
}

fn find_st_api_get_end(code: &str) -> Option<usize> {
    for pat in ["ipcMain.handle(`stApiGet`,", "ipcMain.handle(\"stApiGet\",", "ipcMain.handle('stApiGet',"] {
        if let Some(pos) = code.find(pat) {
            let open_paren = code[pos..].find('(')? + pos;
            let close_paren = find_matching_paren(code, open_paren)?;
            return Some(close_paren + 1);
        }
    }
    None
}

fn find_gmod_pid_expr(code: &str) -> Option<String> {
    for pat in ["ipcMain.handle(`getGmodPid`,()=>", "ipcMain.handle(\"getGmodPid\",()=>"] {
        if let Some(pos) = code.find(pat) {
            let start = pos + pat.len();
            if let Some(end_off) = code[start..].find(".getPid()") {
                let var_name = code[start..start + end_off].trim();
                if !var_name.is_empty() && var_name.len() <= 16 {
                    return Some(format!("{var_name}.getPid()??null"));
                }
            }
        }
    }
    None
}

fn patch_dynamic_main(mut main_code: String) -> Result<String, String> {
    let (_, set_feed_fn, check_upd_fn) = find_updater_parts(&main_code)
        .ok_or_else(|| "Версия Shinri Hub несовместима с патчем (не найден блок autoUpdater).".to_string())?;
    let ipc_end = find_st_api_get_end(&main_code)
        .ok_or_else(|| "Версия Shinri Hub несовместима с патчем (не найден IPC-якорь stApiGet).".to_string())?;

    if let Some((upd_body_idx, _, _)) = find_updater_parts(&main_code) {
        if !main_code[upd_body_idx..main_code.len().min(upd_body_idx + 120)].contains("spReadConfig") {
            main_code.insert_str(upd_body_idx, "let _spU=spReadConfig();if(_spU&&_spU.blockAutoUpdate!==!1)return;");
        }
    }

    let gmod_expr = find_gmod_pid_expr(&main_code).unwrap_or_else(|| "null".to_string());
    let ipc_end_now = find_st_api_get_end(&main_code).unwrap_or(ipc_end);

    let mut ipc_patch = format!(
        r#",spE.ipcMain.handle("sp:getConfig",()=>spReadConfig()),spE.ipcMain.handle("sp:setConfig",(e,t)=>{{if(!t||typeof t!="object")return!1;return spWriteConfig(t)}}),spE.ipcMain.handle("sp:getSysStats",()=>{{let tot=spOs.totalmem(),free=spOs.freemem(),pct=tot>0?Math.round(((tot-free)/tot)*100):0;return{{ramUsedPct:pct,ramFreeGB:+(free/1073741824).toFixed(1),ramTotalGB:+(tot/1073741824).toFixed(1),gmodPid:{gmod_expr}}}}}),spE.ipcMain.handle("sp:getNetDiag",()=>spGetNetDiag()),spE.ipcMain.handle("sp:trimMemory",async()=>{{try{{let w=spGetMainWin();if(w){{await w.webContents.session.clearCache();w.webContents.setBackgroundThrottling(!0)}}return!0}}catch{{return!1}}}}),spE.ipcMain.handle("sp:checkHubUpdateNow",async()=>{{{set_feed_fn}();return await {check_upd_fn}()}})"#
    );
    if !main_code.contains("--max-old-space-size") && !main_code.contains("renderer-process-limit") {
        ipc_patch.push_str(
            r#",spE.app.commandLine.appendSwitch("js-flags","--max-old-space-size=192"),spE.app.commandLine.appendSwitch("renderer-process-limit","1")"#,
        );
    }
    main_code.insert_str(ipc_end_now, &ipc_patch);

    if let Some(hide_pos) = main_code.find(".on(`hide`,()=>{") {
        let insert_at = hide_pos + ".on(`hide`,()=>{".len();
        main_code.insert_str(
            insert_at,
            "let _spC=spReadConfig();if(_spC.autoTrimOnHide!==!1){let _spW=spGetMainWin();_spW?.webContents.setBackgroundThrottling(!0);_spW?.webContents.session.clearCache().catch(()=>{});}",
        );
    }

    let spawn_marker = ".spawn)(t.stubPath,";
    let spawn_pos = main_code
        .find(spawn_marker)
        .ok_or_else(|| "Версия Shinri Hub несовместима с патчем (не найден spawn запуска игры).".to_string())?;
    let args_start = spawn_pos + spawn_marker.len();
    let cwd_off = main_code[args_start..]
        .find(",{cwd:t.hostDir")
        .ok_or_else(|| "Версия Shinri Hub несовместима с патчем (не найден cwd аргумент spawn).".to_string())?;
    let args_end = args_start + cwd_off;
    let orig_args = main_code[args_start..args_end].to_string();

    let pre_slice = &main_code[spawn_pos.saturating_sub(24)..spawn_pos];
    let pid_var = pre_slice
        .rfind('=')
        .and_then(|eq| find_ident_before(pre_slice, eq))
        .unwrap_or_else(|| "r".to_string());

    let stmt_end_off = main_code[args_end..]
        .find("windowsHide:!1});")
        .ok_or_else(|| "Версия Shinri Hub несовместима с патчем (не найден конец spawn).".to_string())?;
    let after_stmt = args_end + stmt_end_off + "windowsHide:!1});".len();
    main_code.insert_str(after_stmt, &format!("spBoostPid({pid_var}?.pid);"));
    main_code.replace_range(args_start..args_end, &format!("spApplyLaunchArgs({orig_args})"));

    Ok(format!("{MAIN_HELPERS}\n{main_code}"))
}

pub fn detect_hub_roots() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(&local_app).join("Programs").join("Shinri Hub"));
        candidates.push(PathBuf::from(&local_app).join("Shinri Hub"));
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(PathBuf::from(&pf).join("Shinri Hub"));
    }
    if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
        candidates.push(PathBuf::from(&pf86).join("Shinri Hub"));
    }
    for drive in ["C", "D", "E", "F"] {
        candidates.push(PathBuf::from(format!("{drive}:\\Shinri Hub")));
        candidates.push(PathBuf::from(format!("{drive}:\\shinri\\Shinri Hub")));
        candidates.push(PathBuf::from(format!("{drive}:\\Games\\Shinri Hub")));
    }

    for reg_root in [
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ] {
        if let Ok(out) = Command::new("reg.exe")
            .args(["query", reg_root, "/s", "/f", "Shinri Hub", "/d"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.contains("REG_SZ")
                    && (trimmed.contains("InstallLocation") || trimmed.contains("DisplayIcon"))
                {
                    if let Some((_, val)) = trimmed.split_once("REG_SZ") {
                        let cleaned = val
                            .trim()
                            .trim_matches('"')
                            .split(',')
                            .next()
                            .unwrap_or("")
                            .trim();
                        let p = PathBuf::from(cleaned);
                        if p.is_file() {
                            if let Some(parent) = p.parent() {
                                candidates.push(parent.to_path_buf());
                            }
                        } else if p.is_dir() {
                            candidates.push(p);
                        }
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    for c in candidates {
        if is_valid_hub_root(&c) && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

pub fn probe_network_summary() -> Option<String> {
    let out = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            "Get-NetAdapter | Where-Object Status -eq 'Up' | ForEach-Object { \"$($_.Name)|$($_.InterfaceDescription)\" }",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut notes = Vec::new();
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        let name = line.split('|').next().unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        if lower.contains("happ")
            || lower.contains("xray")
            || lower.contains("wintun")
            || lower.contains("wireguard")
            || lower.contains("tun")
        {
            notes.push(format!("Активен VPN/TUN: {name} (добавь shinri-trial.exe и 185.71.66.0/24, 186.246.32.0/24 в direct)"));
        } else if lower.contains("virtualbox") || lower.contains("vmware") {
            notes.push(format!("Активен виртуальный адаптер: {name}"));
        }
    }
    if notes.is_empty() {
        None
    } else {
        Some(notes.join("; "))
    }
}

pub fn is_valid_hub_root(root: &Path) -> bool {
    root.join("Shinri Hub.exe").is_file() && root.join("resources").join("app.asar").is_file()
}

pub fn is_hub_running() -> bool {
    Command::new("tasklist.exe")
        .args(["/FI", "IMAGENAME eq Shinri Hub.exe", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains("shinri hub.exe"))
        .unwrap_or(false)
}

pub fn close_hub_process() -> Result<(), String> {
    let status = Command::new("taskkill.exe")
        .args(["/IM", "Shinri Hub.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Не удалось запустить taskkill: {e}"))?;
    if !status.success() && is_hub_running() {
        return Err("Не удалось закрыть Shinri Hub.exe. Закройте его вручную.".to_string());
    }
    std::thread::sleep(std::time::Duration::from_millis(350));
    Ok(())
}

pub fn inspect_target(root: &Path) -> TargetStatus {
    let hub_running = is_hub_running();
    if root.as_os_str().is_empty() {
        return TargetStatus {
            kind: TargetKind::Empty,
            hub_running,
        };
    }
    if !root.exists() {
        return TargetStatus {
            kind: TargetKind::Invalid("Указанная папка не существует".to_string()),
            hub_running,
        };
    }
    if !root.join("Shinri Hub.exe").is_file() {
        return TargetStatus {
            kind: TargetKind::Invalid(
                "В папке нет Shinri Hub.exe. Укажите именно корневую папку лаунчера.".to_string(),
            ),
            hub_running,
        };
    }
    let asar_path = root.join("resources").join("app.asar");
    if !asar_path.is_file() {
        return TargetStatus {
            kind: TargetKind::Invalid("Не найден файл resources\\app.asar".to_string()),
            hub_running,
        };
    }
    let perf_bak_exists = root.join("resources").join("app.asar.perf.bak").is_file();
    let legacy_bak_exists = root.join("resources").join("app.asar.bak").is_file();
    let installed = match AsarArchive::from_file(&asar_path) {
        Ok(arc) => arc.has_file("packages/renderer/dist/shinri-perf.js"),
        Err(_) => false,
    };
    let kind = if installed {
        TargetKind::ModInstalled {
            has_backup: perf_bak_exists || legacy_bak_exists,
        }
    } else {
        TargetKind::Clean
    };
    TargetStatus { kind, hub_running }
}

pub fn install_mod(
    root: &Path,
    create_backup: bool,
    clean_userdata: bool,
    close_if_running: bool,
    log: &mut Vec<String>,
) -> Result<(), String> {
    install_mod_inner(root, create_backup, clean_userdata, true, close_if_running, log)
}

fn install_mod_inner(
    root: &Path,
    create_backup: bool,
    clean_userdata: bool,
    check_running: bool,
    close_if_running: bool,
    log: &mut Vec<String>,
) -> Result<(), String> {
    if !is_valid_hub_root(root) {
        return Err("Указана неверная корневая папка Shinri Hub".to_string());
    }

    if check_running && is_hub_running() {
        if close_if_running {
            log.push("Завершение запущенного Shinri Hub...".to_string());
            close_hub_process()?;
        } else {
            return Err("Shinri Hub сейчас запущен. Закройте его перед установкой.".to_string());
        }
    }

    let resources_dir = root.join("resources");
    let asar_path = resources_dir.join("app.asar");
    let perf_bak_path = resources_dir.join("app.asar.perf.bak");
    let studio_bak_path = resources_dir.join("app.asar.bak");
    let tmp_path = resources_dir.join("app.asar.perf.tmp");

    let (source_path, need_backup, wipe_stale_studio_bak) = if perf_bak_path.is_file() {
        let bak_ok = AsarArchive::from_file(&perf_bak_path)
            .map(|a| !a.has_file("packages/renderer/dist/shinri-perf.js"))
            .unwrap_or(false);
        if bak_ok {
            log.push("Найден бэкап app.asar.perf.bak — обновляем поверх предыдущего состояния...".to_string());
            let had_studio = AsarArchive::from_file(&asar_path)
                .map(|a| a.has_file("packages/renderer/dist/shinri-custom.js"))
                .unwrap_or(false);
            let bak_has_studio = AsarArchive::from_file(&perf_bak_path)
                .map(|a| a.has_file("packages/renderer/dist/shinri-custom.js"))
                .unwrap_or(false);
            (perf_bak_path.clone(), false, had_studio && !bak_has_studio && studio_bak_path.is_file())
        } else {
            return Err("Файл бэкапа app.asar.perf.bak повреждён.".to_string());
        }
    } else {
        let probe = AsarArchive::from_file(&asar_path)?;
        if probe.has_file("packages/renderer/dist/shinri-perf.js") {
            return Err("В app.asar уже установлен Shinri Performance, но отсутствует app.asar.perf.bak.".to_string());
        }
        (asar_path.clone(), create_backup, false)
    };

    log.push("Чтение структуры app.asar...".to_string());
    let archive = AsarArchive::from_file(&source_path)?;

    let main_bytes = archive.read_file_bytes("packages/main/dist/index.cjs")?;
    let main_raw = String::from_utf8(main_bytes)
        .map_err(|_| "Файл packages/main/dist/index.cjs не является UTF-8".to_string())?;

    let html_bytes = archive.read_file_bytes("packages/renderer/dist/index.html")?;
    let mut html_code = String::from_utf8(html_bytes)
        .map_err(|_| "Файл packages/renderer/dist/index.html не является UTF-8".to_string())?;

    if !html_code.contains(HTML_HEAD_TARGET) {
        return Err("Версия Shinri Hub несовместима с патчем (не найден CSS-якорь в index.html).".to_string());
    }

    log.push("Внедрение оптимизаций RAM, UDP/пинга и FPS (поверх активной сборки)...".to_string());
    let main_code = patch_dynamic_main(main_raw)?;
    html_code = html_code.replacen(HTML_HEAD_TARGET, HTML_HEAD_PATCH, 1);

    let mut overrides = HashMap::new();
    overrides.insert("packages/main/dist/index.cjs".to_string(), main_code.into_bytes());
    overrides.insert("packages/renderer/dist/index.html".to_string(), html_code.into_bytes());
    overrides.insert("packages/renderer/dist/shinri-perf.css".to_string(), MOD_CSS.to_vec());
    overrides.insert("packages/renderer/dist/shinri-perf.js".to_string(), MOD_JS.to_vec());

    log.push("Пересборка и проверка SHA256-хешей app.asar...".to_string());
    archive.repack_to_file(&tmp_path, &overrides, &[])?;

    if need_backup {
        log.push("Сохранение базы отката resources\\app.asar.perf.bak (существующие моды сохраняются)...".to_string());
        if let Err(e) = fs::copy(&asar_path, &perf_bak_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Ошибка создания бэкапа app.asar.perf.bak: {e}"));
        }
    }

    if let Err(e) = fs::rename(&tmp_path, &asar_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("Не удалось заменить app.asar: {e}"));
    }

    if wipe_stale_studio_bak {
        let _ = fs::remove_file(&studio_bak_path);
    }

    if let Ok(cur_exe) = std::env::current_exe() {
        let is_hud_self = cur_exe
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("shinri-hud.exe"))
            .unwrap_or(false);
        if !is_hud_self {
            let _ = fs::copy(&cur_exe, resources_dir.join("shinri-hud.exe"));
        }
    }

    if clean_userdata {
        clear_mod_userdata(log);
    }

    log.push("Готово! Мод Shinri Performance успешно установлен.".to_string());
    Ok(())
}

pub fn uninstall_mod(root: &Path, close_if_running: bool, log: &mut Vec<String>) -> Result<(), String> {
    uninstall_mod_inner(root, true, close_if_running, log)
}

fn uninstall_mod_inner(
    root: &Path,
    check_running: bool,
    close_if_running: bool,
    log: &mut Vec<String>,
) -> Result<(), String> {
    if !is_valid_hub_root(root) {
        return Err("Указана неверная корневая папка Shinri Hub".to_string());
    }

    if check_running && is_hub_running() {
        if close_if_running {
            log.push("Завершение запущенного Shinri Hub...".to_string());
            close_hub_process()?;
        } else {
            return Err("Shinri Hub сейчас запущен. Закройте его перед удалением мода.".to_string());
        }
    }

    let resources_dir = root.join("resources");
    let asar_path = resources_dir.join("app.asar");
    let perf_bak_path = resources_dir.join("app.asar.perf.bak");
    let legacy_bak_path = resources_dir.join("app.asar.bak");

    let restore_from = if perf_bak_path.is_file() {
        Some((perf_bak_path, "app.asar.perf.bak"))
    } else if legacy_bak_path.is_file() {
        Some((legacy_bak_path, "app.asar.bak"))
    } else {
        None
    };

    if let Some((bak_file, label)) = restore_from {
        log.push(format!("Восстановление app.asar из {label}..."));
        fs::copy(&bak_file, &asar_path)
            .map_err(|e| format!("Ошибка восстановления app.asar: {e}"))?;
        let _ = fs::remove_file(&bak_file);
        let _ = fs::remove_file(resources_dir.join("shinri-hud.exe"));
        clear_mod_userdata(log);
        log.push("Shinri Performance удалён, предыдущее состояние Shinri Hub восстановлено.".to_string());
        return Ok(());
    }

    Err("Не найден файл резервной копии app.asar.perf.bak.".to_string())
}

fn clear_mod_userdata(log: &mut Vec<String>) {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let base = PathBuf::from(appdata);
        for sub in ["st-hub", "Shinri Trial"] {
            let p = base.join(sub).join("shinri-perf.json");
            if p.is_file() && fs::remove_file(&p).is_ok() {
                log.push(format!("Очищен конфиг оптимизатора ({sub}): shinri-perf.json"));
            }
        }
    }
}

pub fn launch_hub(root: &Path) -> Result<(), String> {
    let exe = root.join("Shinri Hub.exe");
    if !exe.is_file() {
        return Err("Не найден Shinri Hub.exe".to_string());
    }
    Command::new(exe)
        .spawn()
        .map_err(|e| format!("Не удалось запустить Shinri Hub: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_roundtrip_for(env_var: &str, tmp_name: &str) {
        let Some(orig) = std::env::var_os(env_var).map(PathBuf::from) else {
            return;
        };
        if !orig.is_file() {
            return;
        }
        let tmp_root = std::env::temp_dir().join(tmp_name);
        let res_dir = tmp_root.join("resources");
        let _ = fs::remove_dir_all(&tmp_root);
        fs::create_dir_all(&res_dir).unwrap();
        fs::write(tmp_root.join("Shinri Hub.exe"), b"stub").unwrap();
        fs::copy(&orig, res_dir.join("app.asar")).unwrap();

        let st1 = inspect_target(&tmp_root);
        assert_eq!(st1.kind, TargetKind::Clean);

        let mut logs = Vec::new();
        install_mod_inner(&tmp_root, true, false, false, false, &mut logs).unwrap();
        assert!(res_dir.join("app.asar.perf.bak").is_file());

        let st2 = inspect_target(&tmp_root);
        assert_eq!(st2.kind, TargetKind::ModInstalled { has_backup: true });

        let patched = AsarArchive::from_file(&res_dir.join("app.asar")).unwrap();
        assert!(patched.has_file("packages/renderer/dist/shinri-perf.css"));
        assert!(patched.has_file("packages/renderer/dist/shinri-perf.js"));
        let main_js = String::from_utf8(patched.read_file_bytes("packages/main/dist/index.cjs").unwrap()).unwrap();
        assert!(main_js.contains("sp:getConfig"));
        assert!(main_js.contains("sp:getNetDiag"));
        assert!(main_js.contains("sp:trimMemory"));
        assert!(main_js.contains("net_maxroutable"));
        assert!(main_js.contains("gmod_mcore_test"));
        assert!(!main_js.contains("C:\\Users\\"));

        let perf_js = String::from_utf8(patched.read_file_bytes("packages/renderer/dist/shinri-perf.js").unwrap()).unwrap();
        assert!(!perf_js.contains("keydown"));
        assert!(!perf_js.contains("F8"));

        let check_js_path = tmp_root.join("check_perf_main.cjs");
        fs::write(&check_js_path, main_js.as_bytes()).unwrap();
        let node_status = Command::new("node")
            .args(["--check", check_js_path.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(node_status.success());

        let check_perf_path = tmp_root.join("check_perf_client.js");
        fs::write(&check_perf_path, MOD_JS).unwrap();
        let perf_status = Command::new("node")
            .args(["--check", check_perf_path.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(perf_status.success());

        let mut logs2 = Vec::new();
        install_mod_inner(&tmp_root, true, false, false, false, &mut logs2).unwrap();

        let mut logs3 = Vec::new();
        uninstall_mod_inner(&tmp_root, false, false, &mut logs3).unwrap();
        let st3 = inspect_target(&tmp_root);
        assert_eq!(st3.kind, TargetKind::Clean);
        assert!(!res_dir.join("app.asar.perf.bak").exists());

        let _ = fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn perf_roundtrip_23196() {
        test_roundtrip_for("SHINRI_TEST_ORIG_ASAR", "shinri_perf_test_23196");
    }

    #[test]
    fn perf_roundtrip_38213() {
        test_roundtrip_for("SHINRI_TEST_38213_ASAR", "shinri_perf_test_38213");
    }

    #[test]
    fn perf_stacks_on_top_of_wallpaper_mod_and_preserves_it() {
        let Some(orig) = std::env::var_os("SHINRI_TEST_38213_ASAR").map(PathBuf::from) else {
            return;
        };
        if !orig.is_file() {
            return;
        }
        let tmp_root = std::env::temp_dir().join("shinri_perf_stack_test_38213");
        let res_dir = tmp_root.join("resources");
        let _ = fs::remove_dir_all(&tmp_root);
        fs::create_dir_all(&res_dir).unwrap();
        fs::write(tmp_root.join("Shinri Hub.exe"), b"stub").unwrap();
        fs::copy(&orig, res_dir.join("app.asar.bak")).unwrap();

        let base = AsarArchive::from_file(&orig).unwrap();
        let mut main_wp = String::from_utf8(base.read_file_bytes("packages/main/dist/index.cjs").unwrap()).unwrap();
        let mut html_wp = String::from_utf8(base.read_file_bytes("packages/renderer/dist/index.html").unwrap()).unwrap();
        main_wp = main_wp.replacen("t.args,{cwd:t.hostDir", "scApplyArgs(t.args),{cwd:t.hostDir", 1);
        main_wp.push_str("\nfunction scApplyArgs(a){return a}\n");
        html_wp = html_wp.replacen(HTML_HEAD_TARGET, "<script defer src=\"./shinri-custom.js\"></script></head>", 1);
        let mut wp_over = HashMap::new();
        wp_over.insert("packages/main/dist/index.cjs".to_string(), main_wp.into_bytes());
        wp_over.insert("packages/renderer/dist/index.html".to_string(), html_wp.into_bytes());
        wp_over.insert("packages/renderer/dist/shinri-custom.js".to_string(), b"window.__wp=1;".to_vec());
        base.repack_to_file(&res_dir.join("app.asar"), &wp_over, &[]).unwrap();

        let mut logs = Vec::new();
        install_mod_inner(&tmp_root, true, false, false, false, &mut logs).unwrap();

        let stacked = AsarArchive::from_file(&res_dir.join("app.asar")).unwrap();
        assert!(stacked.has_file("packages/renderer/dist/shinri-custom.js"));
        assert!(stacked.has_file("packages/renderer/dist/shinri-perf.js"));
        let stacked_html = String::from_utf8(stacked.read_file_bytes("packages/renderer/dist/index.html").unwrap()).unwrap();
        assert!(stacked_html.contains("shinri-custom.js"));
        assert!(stacked_html.contains("shinri-perf.js"));

        let stacked_main = String::from_utf8(stacked.read_file_bytes("packages/main/dist/index.cjs").unwrap()).unwrap();
        assert!(stacked_main.contains("spApplyLaunchArgs(scApplyArgs(t.args))"));
        let check_js_path = tmp_root.join("check_stacked_main.cjs");
        fs::write(&check_js_path, stacked_main.as_bytes()).unwrap();
        let node_status = Command::new("node")
            .args(["--check", check_js_path.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(node_status.success());

        let mut logs_un = Vec::new();
        uninstall_mod_inner(&tmp_root, false, false, &mut logs_un).unwrap();
        let restored = AsarArchive::from_file(&res_dir.join("app.asar")).unwrap();
        assert!(restored.has_file("packages/renderer/dist/shinri-custom.js"));
        assert!(!restored.has_file("packages/renderer/dist/shinri-perf.js"));
        assert!(res_dir.join("app.asar.bak").is_file());

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
