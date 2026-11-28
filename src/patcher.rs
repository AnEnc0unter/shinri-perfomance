use crate::asar::AsarArchive;
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MOD_CSS: &[u8] = include_bytes!("../assets/shinri-perf.css");
const MOD_JS: &[u8] = include_bytes!("../assets/shinri-perf.js");

const MAIN_RI_TARGET: &str = "function Ri(){d.app.isPackaged&&(Mi(),Ni(),setInterval(()=>{Ni()},ji))}";
const MAIN_IPC_TARGET: &str = "d.ipcMain.handle(`stApiGet`,(e,t)=>Yi(t))";
const MAIN_SPAWN_STOCK_ARGS: &str = "let r=(0,v.spawn)(t.stubPath,t.args,{cwd:t.hostDir,env:t.env,detached:!0,stdio:`ignore`,windowsHide:!1});";
const MAIN_SPAWN_STUDIO_ARGS: &str = "r=(0,v.spawn)(t.stubPath,scExtra.length?[...t.args,...scExtra]:t.args,{cwd:t.hostDir,env:t.env,detached:!0,stdio:`ignore`,windowsHide:!1});";
const MAIN_HIDE_TARGET: &str = "H.on(`hide`,()=>{H?.webContents.send(`hubWindowVisible`,!1)})";

const HTML_HEAD_TARGET: &str = "</head>";
const HTML_HEAD_PATCH: &str = r#"  <link rel="stylesheet" href="./shinri-perf.css">
  <script defer src="./shinri-perf.js"></script>
</head>"#;

const MAIN_HELPERS: &str = r#"
function spConfigPath(){return(0,m.join)(d.app.getPath("userData"),"shinri-perf.json")}
function spReadConfig(){
  let fb={netFix:!0,fpsFix:!0,highPriority:!0,reduceHubFx:!0,autoTrimOnHide:!0,blockAutoUpdate:!0,customArgs:""};
  try{
    let fp=spConfigPath();
    if((0,p.existsSync)(fp)){
      let parsed=JSON.parse((0,p.readFileSync)(fp,"utf8"));
      if(parsed&&typeof parsed=="object")return{...fb,...parsed};
    }
  }catch{}
  return fb;
}
function spWriteConfig(e){
  try{(0,p.writeFileSync)(spConfigPath(),JSON.stringify(e,null,2),"utf8");return!0}catch{return!1}
}
function spGetNetDiag(){
  let ifaces=x.networkInterfaces(),vpn=[],virtualNics=[],lan=[];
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
  if(spCfg.highPriority!==!1&&pid){
    try{v.execFile("powershell.exe",["-NoProfile","-Command",`(Get-Process -Id ${pid} -ErrorAction SilentlyContinue).PriorityClass = 'High'`],{windowsHide:!0},()=>{})}catch{}
  }
}
"#;

const MAIN_RI_PATCH: &str = "function Ri(){let e=spReadConfig();if(e&&e.blockAutoUpdate!==!1)return;d.app.isPackaged&&(Mi(),Ni(),setInterval(()=>{Ni()},ji))}";

const MAIN_IPC_PATCH: &str = r#",d.ipcMain.handle("sp:getConfig",()=>spReadConfig()),d.ipcMain.handle("sp:setConfig",(e,t)=>{if(!t||typeof t!="object")return!1;return spWriteConfig(t)}),d.ipcMain.handle("sp:getSysStats",()=>{let tot=x.totalmem(),free=x.freemem(),pct=tot>0?Math.round(((tot-free)/tot)*100):0;return{ramUsedPct:pct,ramFreeGB:+(free/1073741824).toFixed(1),ramTotalGB:+(tot/1073741824).toFixed(1),gmodPid:ai.getPid()??null}}),d.ipcMain.handle("sp:getNetDiag",()=>spGetNetDiag()),d.ipcMain.handle("sp:trimMemory",async()=>{try{if(H){await H.webContents.session.clearCache();H.webContents.setBackgroundThrottling(!0)}return!0}catch{return!1}}),d.ipcMain.handle("sp:checkHubUpdateNow",async()=>{Mi();return await Ni()})"#;

const MAIN_FLAGS_PATCH: &str = r#",d.app.commandLine.appendSwitch("js-flags","--max-old-space-size=192"),d.app.commandLine.appendSwitch("renderer-process-limit","1")"#;

const MAIN_HIDE_PATCH: &str = r#"H.on(`hide`,()=>{H?.webContents.send(`hubWindowVisible`,!1);let sc=spReadConfig();if(sc.autoTrimOnHide!==!1){H?.webContents.setBackgroundThrottling(!0);H?.webContents.session.clearCache().catch(()=>{})}})"#;

const MAIN_SPAWN_STOCK_PATCH: &str = "let r=(0,v.spawn)(t.stubPath,spApplyLaunchArgs(t.args),{cwd:t.hostDir,env:t.env,detached:!0,stdio:`ignore`,windowsHide:!1});spBoostPid(r?.pid);";
const MAIN_SPAWN_STUDIO_PATCH: &str = "r=(0,v.spawn)(t.stubPath,spApplyLaunchArgs(scExtra.length?[...t.args,...scExtra]:t.args),{cwd:t.hostDir,env:t.env,detached:!0,stdio:`ignore`,windowsHide:!1});spBoostPid(r?.pid);";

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

    let source_path = if perf_bak_path.is_file() {
        log.push("Найден бэкап app.asar.perf.bak — обновляем поверх предыдущего состояния...".to_string());
        perf_bak_path.clone()
    } else {
        let probe = AsarArchive::from_file(&asar_path)?;
        if probe.has_file("packages/renderer/dist/shinri-perf.js") {
            return Err("В app.asar уже установлен Shinri Performance, но отсутствует app.asar.perf.bak.".to_string());
        }
        if create_backup {
            log.push("Сохранение базы отката resources\\app.asar.perf.bak (существующие моды сохраняются)...".to_string());
            fs::copy(&asar_path, &perf_bak_path)
                .map_err(|e| format!("Ошибка создания бэкапа app.asar.perf.bak: {e}"))?;
        }
        asar_path.clone()
    };

    log.push("Чтение структуры app.asar...".to_string());
    let archive = AsarArchive::from_file(&source_path)?;

    let main_bytes = archive.read_file_bytes("packages/main/dist/index.cjs")?;
    let mut main_code = String::from_utf8(main_bytes)
        .map_err(|_| "Файл packages/main/dist/index.cjs не является UTF-8".to_string())?;

    if !main_code.contains(MAIN_IPC_TARGET) {
        return Err("Версия Shinri Hub несовместима с патчем (не найден IPC-якорь в index.cjs).".to_string());
    }

    let html_bytes = archive.read_file_bytes("packages/renderer/dist/index.html")?;
    let mut html_code = String::from_utf8(html_bytes)
        .map_err(|_| "Файл packages/renderer/dist/index.html не является UTF-8".to_string())?;

    if !html_code.contains(HTML_HEAD_TARGET) {
        return Err("Версия Shinri Hub несовместима с патчем (не найден CSS-якорь в index.html).".to_string());
    }

    log.push("Внедрение оптимизаций RAM, UDP/пинга и FPS (поверх активной сборки)...".to_string());

    if main_code.contains(MAIN_RI_TARGET) {
        main_code = main_code.replacen(MAIN_RI_TARGET, MAIN_RI_PATCH, 1);
    }

    let mut ipc_add = MAIN_IPC_PATCH.to_string();
    if !main_code.contains("--max-old-space-size") && !main_code.contains("renderer-process-limit") {
        ipc_add.push_str(MAIN_FLAGS_PATCH);
    }
    main_code = main_code.replacen(MAIN_IPC_TARGET, &format!("{MAIN_IPC_TARGET}{ipc_add}"), 1);

    if main_code.contains(MAIN_SPAWN_STOCK_ARGS) {
        main_code = main_code.replacen(MAIN_SPAWN_STOCK_ARGS, MAIN_SPAWN_STOCK_PATCH, 1);
    } else if main_code.contains(MAIN_SPAWN_STUDIO_ARGS) {
        main_code = main_code.replacen(MAIN_SPAWN_STUDIO_ARGS, MAIN_SPAWN_STUDIO_PATCH, 1);
    } else {
        return Err("Не найден совместимый вызов запуска игры в index.cjs.".to_string());
    }

    if main_code.contains(MAIN_HIDE_TARGET) {
        main_code = main_code.replacen(MAIN_HIDE_TARGET, MAIN_HIDE_PATCH, 1);
    }

    main_code.push('\n');
    main_code.push_str(MAIN_HELPERS);

    html_code = html_code.replacen(HTML_HEAD_TARGET, HTML_HEAD_PATCH, 1);

    let mut overrides = HashMap::new();
    overrides.insert("packages/main/dist/index.cjs".to_string(), main_code.into_bytes());
    overrides.insert("packages/renderer/dist/index.html".to_string(), html_code.into_bytes());
    overrides.insert("packages/renderer/dist/shinri-perf.css".to_string(), MOD_CSS.to_vec());
    overrides.insert("packages/renderer/dist/shinri-perf.js".to_string(), MOD_JS.to_vec());

    log.push("Пересборка и проверка SHA256-хешей app.asar...".to_string());
    archive.repack_to_file(&asar_path, &overrides, &[])?;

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

    #[test]
    fn perf_install_reinstall_and_uninstall_roundtrip() {
        let Some(orig) = std::env::var_os("SHINRI_TEST_ORIG_ASAR").map(PathBuf::from) else {
            return;
        };
        if !orig.is_file() {
            return;
        }
        let tmp_root = std::env::temp_dir().join("shinri_perf_test_hub");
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
    fn perf_stacks_on_top_of_wallpaper_mod_and_preserves_it() {
        let Some(orig) = std::env::var_os("SHINRI_TEST_ORIG_ASAR").map(PathBuf::from) else {
            return;
        };
        if !orig.is_file() {
            return;
        }
        let tmp_root = std::env::temp_dir().join("shinri_perf_stack_test_hub");
        let res_dir = tmp_root.join("resources");
        let _ = fs::remove_dir_all(&tmp_root);
        fs::create_dir_all(&res_dir).unwrap();
        fs::write(tmp_root.join("Shinri Hub.exe"), b"stub").unwrap();
        fs::copy(&orig, res_dir.join("app.asar.bak")).unwrap();

        let base = AsarArchive::from_file(&orig).unwrap();
        let mut main_wp = String::from_utf8(base.read_file_bytes("packages/main/dist/index.cjs").unwrap()).unwrap();
        let mut html_wp = String::from_utf8(base.read_file_bytes("packages/renderer/dist/index.html").unwrap()).unwrap();
        main_wp = main_wp.replacen(
            MAIN_SPAWN_STOCK_ARGS,
            "let scExtra=[];let r=(0,v.spawn)(t.stubPath,scExtra.length?[...t.args,...scExtra]:t.args,{cwd:t.hostDir,env:t.env,detached:!0,stdio:`ignore`,windowsHide:!1});",
            1,
        );
        html_wp = html_wp.replacen(HTML_HEAD_TARGET, "<script defer src=\"./custom-wallpaper.js\"></script></head>", 1);
        let mut wp_over = HashMap::new();
        wp_over.insert("packages/main/dist/index.cjs".to_string(), main_wp.into_bytes());
        wp_over.insert("packages/renderer/dist/index.html".to_string(), html_wp.into_bytes());
        wp_over.insert("packages/renderer/dist/custom-wallpaper.js".to_string(), b"window.__wp=1;".to_vec());
        base.repack_to_file(&res_dir.join("app.asar"), &wp_over, &[]).unwrap();

        let mut logs = Vec::new();
        install_mod_inner(&tmp_root, true, false, false, false, &mut logs).unwrap();

        let stacked = AsarArchive::from_file(&res_dir.join("app.asar")).unwrap();
        assert!(stacked.has_file("packages/renderer/dist/custom-wallpaper.js"));
        assert!(stacked.has_file("packages/renderer/dist/shinri-perf.js"));
        let stacked_html = String::from_utf8(stacked.read_file_bytes("packages/renderer/dist/index.html").unwrap()).unwrap();
        assert!(stacked_html.contains("custom-wallpaper.js"));
        assert!(stacked_html.contains("shinri-perf.js"));

        let stacked_main = String::from_utf8(stacked.read_file_bytes("packages/main/dist/index.cjs").unwrap()).unwrap();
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
        assert!(restored.has_file("packages/renderer/dist/custom-wallpaper.js"));
        assert!(!restored.has_file("packages/renderer/dist/shinri-perf.js"));
        assert!(res_dir.join("app.asar.bak").is_file());

        let _ = fs::remove_dir_all(&tmp_root);
    }
}
