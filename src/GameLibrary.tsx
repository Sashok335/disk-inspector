import { X, Folder, HardDrive, ArrowUpRight, FolderOpen, Gamepad2, RefreshCw, Search } from "lucide-react";
import { useEffect, useState, useRef } from "react";
import { api, demoCaches, type ShaderCache, demoLibrary, demoSearch, desktop, driveLabel, size, type Entry, type Drive, type Project, type LibraryGame } from "./data";

const launcherName: Record<LibraryGame["launcher"], string> = {
  steam: "Steam", epic: "Epic Games", minecraft: "Minecraft", hoyo: "HoYoPlay",
  ea: "EA app", ubisoft: "Ubisoft Connect", gog: "GOG", xbox: "Xbox", rockstar: "Rockstar Games",
  kuro: "Kuro Games", riot: "Riot Games", "battle-net": "Battle.net",
};
const indexed = (game: LibraryGame) => game.id.startsWith("index:");
const supportsMove = (game: LibraryGame) => game.id.startsWith("steam:") || game.id.startsWith("epic:");
const gameBytes = (game: LibraryGame) => game.report?.bytes ?? game.reportedBytes;

export function GameLibrary({ onInspect, onPart, scanBusy, revision, drives }: {
  onPart: (scanId: number, entry: Entry) => void;
  drives: Drive[];
  onInspect: (game: LibraryGame) => void;
  scanBusy: boolean;
  revision: number | undefined;
}) {
  const [details,setDetails] = useState<LibraryGame | null>(null);
  const [games, setGames] = useState<LibraryGame[]>(desktop ? [] : demoLibrary);
  const [view,setView] = useState<"games" | "found" | "cache">("games");
  const [caches,setCaches] = useState<ShaderCache[]>(desktop ? [] : demoCaches);
  const [query, setQuery] = useState("");
  const [source, setSource] = useState<LibraryGame["launcher"] | "all">("all");
  const [request, setRequest] = useState(0);
  const [loaded, setLoaded] = useState<{ key: string; error?: string } | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const key = `${revision}:${request}`;
  const busy = desktop && loaded?.key !== key;

  useEffect(() => {
    if (!desktop) return;
    let active = true;
    void api.games().then(({ games: items, caches }) => {
      if (active) { setGames(items); setCaches(caches); setLoaded({ key }); }
    }).catch((error: unknown) => { if (active) setLoaded({ key, error: String(error) }); });
    return () => { active = false; };
  }, [key]);

  const cacheSize = size(caches.reduce((n,c)=>n+c.entry.bytes,0));
  const found = games.filter(indexed);
  const items = (view === "found" ? found : games).filter((game) => (source === "all" || game.launcher === source)
    && [game.name,game.path,launcherName[game.launcher]].join(" ").toLowerCase().includes(query.trim().toLowerCase()))
    .sort((a, b) => (gameBytes(b) ?? -1) - (gameBytes(a) ?? -1) || a.name.localeCompare(b.name));
  const largest = items.reduce((maximum, game) => Math.max(maximum, gameBytes(game) ?? 0), 0);

  async function open(game: LibraryGame, launcher: boolean) {
    setActionError(null);
    if (!desktop) { setActionError("Открытие папки и лаунчера доступно в приложении Windows."); return; }
    try { await api.openGame(game.id, launcher); }
    catch (error) { setActionError(String(error)); }
  }

  return (
    <main className="main tools-main">
      <div className="page-heading"><div><h1>Игровые библиотеки</h1><p>Игры, локальные данные и кэш видеокарты</p></div></div>
      {(actionError || loaded?.error) && <p className="notice" role="status">{actionError || loaded?.error}</p>}
      <section className="panel game-catalog" aria-busy={busy}>
        <div className="library-tabs">
          <div className="segmented" aria-label="Раздел библиотеки">
            <button aria-pressed={view==="games"} onClick={()=>setView("games")}>Все игры <b>{games.length}</b></button>
            <button aria-pressed={view==="found"} onClick={()=>setView("found")}>Только по скану <b>{found.length}</b></button>
            <button aria-pressed={view==="cache"} onClick={()=>setView("cache")}>Кэш шейдеров <b>{cacheSize}</b></button>
          </div>
          {desktop && <button className="icon-button" aria-label="Обновить список игр" disabled={busy}
            onClick={()=>{ setActionError(null); setRequest(value=>value+1); }}><RefreshCw size={17}/></button>}
        </div>
        {busy && <p className="tool-empty quiet" role="status">Читаю игровые библиотеки…</p>}
        {view==="cache" ? <section className="shader-list panel">
          <div className="panel-heading"><h2>Кэш шейдеров</h2><strong>{cacheSize}</strong></div>
          <p>Папки NVIDIA, AMD и DirectX по последним сканам. После очистки игры могут заново компилировать шейдеры.</p>
          {caches.map(({entry,kind,scanId})=><button key={entry.id} onClick={()=>onPart(scanId,entry)}>
            <Folder size={18}/><span><strong>{kind} · {entry.name}</strong><code>{entry.path}</code></span>
            <b>{entry.estimated && "≈ "}{size(entry.bytes)}</b><ArrowUpRight size={16}/>
          </button>)}
          {!busy && !caches.length && <p className="tool-empty">Просканируй системный диск или папку AppData для поиска кэша.</p>}
        </section> : <>
        {view==="found" && <p className="library-guide">В этих папках есть признаки игры, но её установку подтвердить не удалось. Проверь содержимое и сохранения перед очисткой.</p>}
        <div className="tool-toolbar">
          <label className="search tool-search"><Search size={16} aria-hidden="true" />
            <input type="search" aria-label="Найти игру" placeholder="Игра, путь или лаунчер" value={query} onChange={(event) => setQuery(event.target.value)} />
          </label>
          <label className="sort-select"><span className="sr-only">Лаунчер</span>
            <select value={source} onChange={(event) => setSource(event.target.value as typeof source)}>
              <option value="all">Все источники</option>
              {Object.entries(launcherName).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
            </select>
          </label>
        </div>
        {!busy && !items.length && <p className="tool-empty quiet">{query || source !== "all" ? "По этим фильтрам игр нет" : "Поддерживаемые установки игр не найдены"}</p>}
        <ul className="game-library" aria-label="Установленные игры">
          {items.map((game) => {
            const bytes = gameBytes(game);
            return <li key={game.id} className="game-row game-card">
              <div className="game-card-meta">
                <span className="game-glyph" aria-hidden="true"><Gamepad2 size={19} /></span>
                <span>{launcherName[game.launcher]} · {driveLabel(game.path)}{game.id.startsWith("index:") && " · По скану"}</span>
              </div>
              <div className="game-card-title"><h2>{game.name}</h2><code title={game.path}>{game.path}</code></div>
              <div className="game-card-footer">
                <span className="tool-field"><strong>{bytes === null ? "—" : size(bytes)}</strong>
                  <small>{game.report ? game.report.estimated ? "Оценка скана" : "По отчёту" : bytes !== null ? "Данные лаунчера" : "Размер неизвестен"}</small></span>
                <div className="game-actions">
                  <button type="button" className="button secondary" disabled={!game.report && scanBusy} onClick={() => onInspect(game)}>
                    {game.report ? "К отчёту" : "Сканировать"}
                  </button>
                  <button type="button" className="icon-button" title="Открыть папку" aria-label={`Открыть папку ${game.name}`} onClick={() => void open(game, false)}><FolderOpen size={16} /></button>
                  {(game.launcher === "steam" || game.launcher === "epic") &&
                    <button type="button" className="icon-button" title={`Открыть ${launcherName[game.launcher]}`} aria-label={`Открыть ${launcherName[game.launcher]} для ${game.name}`}
                      onClick={() => void open(game, true)}><ArrowUpRight size={16} /></button>}
                </div>
              </div>
              {(game.report || supportsMove(game)) && <button className="text-button game-detail-link" onClick={()=>setDetails(game)}>
                {supportsMove(game) ? "Состав и перенос" : "Состав папки"} <ArrowUpRight size={14}/></button>}
              {bytes !== null && largest > 0 && <span className="game-capacity" aria-hidden="true"><i style={{ width: `${bytes / largest * 100}%` }} /></span>}
            </li>;
          })}
        </ul></>}
      </section>
      {details && <GameDetails game={details} drives={drives} close={()=>setDetails(null)} refresh={(items,cache)=>{setGames(items);setCaches(cache);}} inspect={entry=>{if(details.report) onPart(details.report.scanId,entry);}}/>}
    </main>
  );
}

const partNames: Record<string,string> = {
  saves:"Сохранения и миры", world:"Мир или сохранение", mods:"Моды", dlc:"Дополнения и DLC", packs:"Ресурсы и текстуры",
  runtime:"Версии и библиотеки", cache:"Кэш", captures:"Снимки и повторы", logs:"Журналы",
};

function GameDetails({game, drives, close, inspect, refresh}: {refresh:(items:LibraryGame[], cache:ShaderCache[])=>void; game:LibraryGame; drives:Drive[]; close:()=>void; inspect:(item:Entry)=>void}) {
  const panel = useRef<HTMLDialogElement>(null);
  const [parts,setParts]=useState<Project[]>();
  const [message,setMessage]=useState("");
  const [dest,setDest]=useState("");
  const [volumes,setVolumes]=useState<Drive[] | null>(desktop ? null : drives);
  const [checking,setChecking]=useState(false);
  const [outcome,setOutcome]=useState("");
  const [limit,setLimit]=useState(40);
  useEffect(()=>{
    panel.current?.showModal();
    let valid=true;
    if (desktop && supportsMove(game)) {
      void api.drives().then(items=>{ if(valid) setVolumes(items); })
        .catch(()=>{ if(valid) { setVolumes([]); setMessage("Не удалось проверить свободное место на дисках."); } });
    }
    if (game.report) {
      const fixture=()=>demoSearch("",100).filter(x=>x.entry.parentId===game.report?.folderId)
        .map(({entry})=>({entry,kind:entry.rule==="cache"?"cache":entry.name==="Textures"?"packs":entry.name.toLowerCase()}));
      void (desktop ? api.parts(game.id) : Promise.resolve(fixture())).then(v=>{if(valid)setParts(v);})
        .catch(e=>{if(valid)setMessage(String(e));});
    }
    return ()=>{valid=false;};
  },[game]);
  const total=gameBytes(game);
  const possible=(volumes ?? []).filter(d=>driveLabel(d.path)!==driveLabel(game.path));
  const destination=possible.find(d=>d.path===dest) ?? possible[0];
  const grouped = Object.keys(partNames).filter(kind=>kind!=="world").map(kind=>({
    kind, bytes:(parts??[]).reduce((sum,p)=>sum+(p.kind===kind?p.entry.bytes:0),0)
  })).filter(p=>p.bytes>0);
  const rest=Math.max(0,(total??0)-grouped.reduce((n,g)=>n+g.bytes,0));
  const free=destination?.free;
  return <dialog className="uninstall-dialog game-details" ref={panel} onClose={close} aria-label="Состав игры">
    <div className="preview-heading"><div><h2>{game.name}</h2><p>{launcherName[game.launcher]} · {total!=null?size(total):"Нет замера"}</p></div>
      <button className="icon-button" autoFocus aria-label="Закрыть" onClick={()=>panel.current?.close()}><X size={17}/></button>
    </div>
    {message && <p className="error-text" role="alert">{message}</p>}
    {game.id.startsWith("index:") && <p>Папка найдена в отчёте. Регистрацию игры в лаунчере подтвердить не удалось.</p>}
    {game.report && !parts && !message && <p role="status">Изучаю папки игры…</p>}
    {parts && <>
      <p>Данные внутри папки игры. Сохранения и моды за её пределами в сумму не входят.</p>
      <dl>
        {grouped.map(g=><div key={g.kind}><dt>{partNames[g.kind]}</dt><dd>{size(g.bytes)}</dd></div>)}
        <div><dt>Прочие файлы игры</dt><dd>{size(rest)}</dd></div>
      </dl>
      {parts.some(p=>p.kind==="world") && <p>Отдельные миры уже учтены в размере сохранений.</p>}
      <div className="game-files">
        {parts.slice(0,limit).map(({entry,kind})=><button key={entry.id} className="tool-row-object dev-item" onClick={()=>inspect(entry)}>
          <Folder size={16}/><span><strong>{entry.name}</strong><small>{partNames[kind]}</small></span><b>{size(entry.bytes)}</b><ArrowUpRight size={15}/>
        </button>)}
        {limit<parts.length && <button className="text-button" onClick={()=>setLimit(limit+40)}>Показать ещё</button>}
      </div>
    </>}
    {supportsMove(game) && <section className="move-game">
      <h2><HardDrive size={17}/> Перенос через {launcherName[game.launcher]}</h2>
      {!volumes ? <p role="status">Проверяю диски…</p> : destination ? <><label>Проверить место на другом диске
        <select className="review-select" value={destination.path} onChange={e=>{setDest(e.target.value);setOutcome("");}} disabled={checking}>
          {possible.map(d=><option key={d.path} value={d.path}>{d.path} · {d.free!=null?size(d.free)+" свободно":"нет данных"}</option>)}
        </select></label>
        {total != null && free != null && <p>{free<total?"Недостаточно места для этого объёма.":"Ориентировочно останется "+size(free-total)+"."}</p>}</> :
        <p>Для переноса нужен ещё один локальный диск.</p>}
      {destination && <><p>{game.launcher==="steam" ?
        "В свойствах игры открой «Установленные файлы» и выбери перенос в библиотеку на " + driveLabel(destination.path) :
        "Открой управление игрой в Epic Games. Если доступен перенос, выбери папку на " + driveLabel(destination.path)}. Перед переносом сохрани копию локальных сохранений.</p>
        <p>Файлы перемещает лаунчер. После завершения проверь новый путь здесь.</p>
        {(free==null || total==null) && <p>Для проверки места нужны размер игры и свободный объём диска.</p>}
        <div className="move-actions">
          <button className="button primary" disabled={!desktop || checking || free==null || total==null || free<total} onClick={async()=>{
            setChecking(true);
            setOutcome("");
            try {
              const latest=await api.drives();
              const disk=latest.find(d=>d.path===destination.path);
              setVolumes(latest);
              if (disk?.free==null || total==null || disk.free<total) {
                setOutcome("Свободное место изменилось. Проверь выбранный диск.");
                return;
              }
              if (game.launcher==="steam") await api.storage(game.id);
              else await api.openGame(game.id,true);
            } catch(error) { setOutcome(String(error)); }
            finally {setChecking(false);}
          }}>
            Открыть {launcherName[game.launcher]} <ArrowUpRight size={15}/></button>
          <button className="button secondary" disabled={!desktop || checking} onClick={async()=>{
            setChecking(true); setOutcome("");
            try {
              const result=await api.games();
              refresh(result.games,result.caches);
              const id=game.id.slice(0,-game.path.length);
              const match=result.games.find(g=>g.id===id+g.path && driveLabel(g.path)===driveLabel(destination.path));
              setOutcome(match ? "Лаунчер видит игру здесь — "+match.path : "На выбранном диске установка пока не подтверждена.");
            } catch(error) { setOutcome(String(error)); }
            finally {setChecking(false);}
          }}>{checking?"Проверяю…":"Проверить путь"}</button>
        </div>
      </>}
      {outcome && <p role="status">{outcome}</p>}
    </section>}
  </dialog>;
}
