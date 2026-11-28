# Shinri Performance (`shinri-perfomance`)

Лёгкий мод-оптимизатор FPS, потребления RAM/CPU и стабильности сетевого канала для лаунчера **Shinri Hub** и игры **Shinri Trial** (без тяжёлых визуальных эффектов и без вмешательства в античит или серверный код).

## Что делает мод

1. **Оптимизация Shinri Hub (RAM / CPU / GPU):**
   1. Ограничивает V8-кучу Electron (`--max-old-space-size=192`) и число процессов рендерера (`--renderer-process-limit=1`).
   2. Включает `setBackgroundThrottling(true)` и очистку HTTP-кэша сессии при сворачивании в трей / запуске игры.
   3. Опционально отключает тяжёлые CSS `backdrop-filter` / `text-shadow` внутри интерфейса хаба (`Упростить эффекты`).
   4. Защищает патч от перезаписи автообновлением лаунчера (с ручной проверкой обновлений по кнопке).

2. **Оптимизация пинга и сетевого канала (`netFix`):**
   1. Пробрасывает при запуске `shinri-trial.exe` проверенные клиентские переменные `engine.dll`:
      `+rate 786432 +cl_cmdrate 66 +cl_updaterate 66 +net_maxroutable 1200 +net_splitpacket_maxrate 1048576 +cl_resend 2 +cl_timeout 60 +cl_interp_ratio 1 +cl_lagcompensation 1 +cl_pred_optimize 1`.
   2. Ограничение `net_maxroutable 1200` уменьшает риск фрагментации UDP-пакетов поверх VPN/TUN (MTU 1500), а высокий `net_splitpacket_maxrate` ускоряет прогрузку при подключении к серверу.
   3. Встроенная диагностика сети (`sp:getNetDiag` и аудит в установщике) предупреждает, если активный VPN/TUN (`Happ`, `xray`, `Wintun`, `WireGuard`) или виртуальный адаптер (`VirtualBox`) перехватывает маршруты к игровым серверам, и даёт правила исключений (`shinri-trial.exe`, `185.71.66.0/24`, `186.246.32.0/24`).

3. **Оптимизация FPS и потоков Garry's Mod (`fpsFix`):**
   1. Добавляет проверенные параметры многопоточного рендера и ввода-вывода:
      `-nojoy -novid +gmod_mcore_test 1 +mat_queue_mode 2 +r_queued_decals 1 +r_queued_ropes 1 +cl_threaded_bone_setup 1 +studio_queue_mode 1 +filesystem_max_stdio_read 64 +mem_min_heapsize 128`.
   2. Назначает высокий приоритет CPU (`High`) процессу игры при старте.

4. **Удобная панель в самом хабе (`Perf (F8)`):**
   1. Компактная плашка сверху с текущим `RAM %` и статусом сети (`Direct` / `VPN/TUN` / `VirtualNIC`).
   2. Переключатели всех твиков, ручная очистка кэша RAM, копирование IP-исключений для VPN и доп. флаги запуска.

## Важное ограничение (честно)

Мод оптимизирует клиентскую часть Electron и аргументы запуска Source Engine. Он не меняет файлы `shinri.dll` / `[st-guard]` и не может обойти просадку/зависание на стороне игрового сервера или провайдера/VPN — но диагностика в панели и установщике сразу покажет, если игровой трафик уходит в VPN-туннель.

## Установка

1. Скачайте `ShinriPerfomanceSetup.exe` со страницы [Releases](https://github.com/AnEnc0unter/shinri-perfomance/releases).
2. Укажите корневую папку `Shinri Hub` (где лежит `Shinri Hub.exe`) — установщик найдёт её автоматически.
3. Нажмите **Установить мод** и запустите `Shinri Hub`. Откат к оригиналу доступен одной кнопкой **Удалить мод (откат)**.

## Сборка из исходников (Windows / Rust)

```powershell
cargo test --release
cargo build --release
```
