import { useEffect, useRef, useState, type ReactNode } from "react";
import { Activity, ArrowUp, ChevronRight, Clock3, File, Folder, FolderPlus, HardDrive, RefreshCw, ScanLine, Search, X } from "lucide-react";
import { api, classification, desktop, pathKey, recentReport, reportSource, scanDate, size, type Drive, type Entry, type Scan } from "./data";
import type { OpenMenu } from "./EntryMenu";

export function Overview({ drives, history, loading, refresh, open, show, health, scan, pick, children }: {
  drives: Drive[]; history: Scan[]; loading: boolean; refresh: ()=>void;
  open: (drive:Drive)=>void; show: (scan:Scan)=>void; health?: (drive:Drive)=>void;
  scan: (paths:string[])=>void; pick: ()=>void; children: ReactNode;
}) {
  const [picked, setPicked] = useState<string[]>([]);
  useEffect(() => {
    setPicked(previous => previous.filter(path => drives.some(d => d.path === path)));
  }, [drives]);
  const selected = drives.length < 2 ? [] : picked.filter(path=>drives.some(d=>d.path===path));
  const measured = drives.filter(d=>d.total && d.free!==null);
  const total = measured.reduce((n,d)=>n+d.total!,0);
  const free = measured.reduce((n,d)=>n+d.free!,0);
  const percent = total ? Math.max(0, Math.min(100, 100*(1-free/total))) : 0;
  return <main className="main tools-main overview">
    <div className="page-heading"><h1>Мои диски</h1>
      <button className="button secondary" onClick={pick}><FolderPlus size={16}/>Выбрать папки</button>
    </div>
    {children}
    <section className="panel capacity-summary" aria-label="Общая ёмкость">
      <div className="capacity-gauge" aria-label="Доля занятого места">
        <svg viewBox="0 0 124 124" aria-hidden="true">
          <circle cx="62" cy="62" r="52" stroke="var(--line)"/>
          <circle cx="62" cy="62" r="52" stroke={percent >= 90 ? "var(--danger)" : "var(--accent)"}
            pathLength="100" strokeDasharray={percent+" 100"} transform="rotate(-90 62 62)"/>
          <circle cx="62" cy="62" r="41" pathLength="120" strokeDasharray=".6 1.4" stroke="var(--line-strong)" strokeWidth="3"/>
        </svg>
        <strong>{total ? Math.round(percent)+"%" : "—"}</strong>
      </div>
      <div className="capacity-total"><span>Общая ёмкость</span><strong>{total ? size(total) : "—"}</strong>
        <small>{loading ? "Обновляю данные…" : "Учтено томов "+measured.length+" из "+drives.length}</small></div>
      <div className="capacity-values"><span>Занято</span><strong>{total ? size(total-free) : "—"}</strong></div>
      <div className="capacity-values"><span>Свободно</span><strong>{total ? size(free) : "—"}</strong></div>
    </section>
    {!history.length && !loading && drives.length>0 && <p className="first-scan">
      {drives.length>1 ? "Отметь нужные диски или выбери папку." : "Начни со всего диска или выбери папку."} Сканирование покажет, что занимает место, и ничего не удалит.
    </p>}
    <div className="volume-toolbar"><h2>Диски и тома</h2>
      {desktop && <button className="icon-button" disabled={loading} onClick={refresh} aria-label="Обновить диски" title="Обновить список и свободное место"><RefreshCw className={loading ? "refresh-active" : ""} size={16}/></button>}
      {drives.length>0 && <button className="button primary" disabled={loading}
        onClick={()=>scan(selected.length ? selected : drives.map(d=>d.path))}><ScanLine size={16}/>
        {selected.length ? "Сканировать выбранные ("+selected.length+")" : drives.length===1 ? "Сканировать диск" : "Сканировать все"}
      </button>}
    </div>
    <div className="panel volumes" aria-busy={loading}>
      {!drives.length && <p className="quiet">{loading ? "Получаю список…" : "Диски не найдены. Можно выбрать папку вручную."}</p>}
      {drives.map(d=>{
        const used = d.total && d.free!==null ? Math.min(100,Math.max(0,100-100*d.free/d.total)) : null;
        const prior = recentReport(history,d.path);
        return <div key={d.path} className="volume-row">
          {drives.length>1 && <input type="checkbox" aria-label={"Выбрать "+d.path} checked={selected.includes(d.path)}
            onChange={event=>setPicked(event.target.checked ? [...selected,d.path] : selected.filter(p=>p!==d.path))}/>}
          <button className="volume-name" onClick={()=>open(d)} title={d.path}>
            <HardDrive size={22}/><span><strong>{d.label || d.path}</strong><small>{prior ? scanDate(prior.createdAt) : "Ещё не сканировали"}</small></span>
          </button>
          <div className="volume-meter">{used===null ? "Объём неизвестен" : <>
            <span>{size(d.free!)} свободно из {size(d.total!)}</span><b>{Math.round(used)}% занято</b>
            <i><i style={{width:used+"%",background:used>=90?"var(--danger)":"var(--accent)"}}/></i>
          </>}</div>
          <div className="volume-actions">
            {health && /^[A-Z]:/i.test(d.path) && <button className="button secondary health-link" aria-label={"Состояние диска "+d.path} title="Состояние и тест скорости" onClick={()=>health(d)}><Activity size={17}/><span>Состояние</span></button>}
            <button className="button secondary" onClick={()=>open(d)}>{prior ? "Отчёт" : "Открыть"}<ChevronRight size={14}/></button>
          </div>
        </div>;
      })}
    </div>
    {history.length>0 ? <><div className="volume-toolbar"><h2>Последние отчёты</h2></div>
      <div className="panel recent-reports">{history.slice(0,4).map(report=>
        <button key={report.id} onClick={()=>show(report)}><Clock3 size={16}/><strong title={reportSource(report)}>{reportSource(report)}</strong>
          <span>{scanDate(report.createdAt)}</span><b>{size(report.bytes)}</b><ChevronRight size={16}/></button>)}</div></>
    : null}
  </main>;
}

export function Commands({actions, close}: {actions:{name:string; run:()=>void}[]; close:()=>void}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [query,setQuery] = useState("");
  const [index,setIndex] = useState(0);
  const shown = actions.filter(a=>a.name.toLowerCase().includes(query.trim().toLowerCase()));
  const active = Math.min(index,shown.length-1);
  useEffect(()=>{ dialog.current?.showModal(); },[]);
  useEffect(()=>{ dialog.current?.querySelector(".current")?.scrollIntoView({block:"nearest"}); },[active]);
  function execute(i:number) {
    if (!shown[i]) return;
    dialog.current?.close();
    close();
    shown[i].run();
  }
  return <dialog ref={dialog} className="commands" aria-label="Быстрые команды" onCancel={close}
    onClick={event=>{if(event.target===event.currentTarget) close();}}>
    <div><label><Search size={18}/><input autoFocus placeholder="Найти раздел или действие" aria-label="Поиск команды" aria-describedby="command-current"
      value={query} onChange={e=>{setQuery(e.target.value); setIndex(0);}} onKeyDown={e=>{
        if(e.key==="Enter") execute(active);
        if(shown.length && (e.key==="ArrowDown" || e.key==="ArrowUp")) {
          e.preventDefault();
          setIndex((active + (e.key==="ArrowDown" ? 1 : -1) + shown.length)%shown.length);
        }
      }}/><kbd>Esc</kbd></label>
      <span className="sr-only" aria-live="polite" id="command-current">{shown[active]?.name}</span>
      <div className="command-list" role="group" aria-label="Результаты">{shown.map((action,i)=>
        <button key={action.name} className={i===active ? "current" : ""} onClick={()=>execute(i)}>{action.name}<ChevronRight size={15}/></button>)}
        {!shown.length && <p role="status">Ничего не найдено</p>}</div>
    </div>
  </dialog>;
}

const exclusionsKey = "disk-inspector.exclusions";
export function savedExclusions(): string[] {
  try {
    const saved:unknown = JSON.parse(localStorage.getItem(exclusionsKey)||"[]");
    return Array.isArray(saved) ? saved.filter(p=>typeof p==="string" && p) : [];
  } catch { return []; }
}

export function Exclusions({paths,change}: {paths:string[];change:(paths:string[])=>void}) {
  const [error,setError] = useState("");
  function save(next:string[]) {
    try { localStorage.setItem(exclusionsKey, JSON.stringify(next)); change(next); setError(""); }
    catch { setError("Не удалось сохранить исключения."); }
  }
  async function pick() {
    try {
      const folders=await api.pickFolders();
      if(folders) save([...new Map([...paths,...folders].map(p=>[pathKey(p),p])).values()]);
    } catch(e) {setError(String(e));}
  }
  return <section className="panel exclusions"><div><h2>Исключения сканирования</h2>
    <button className="button secondary" onClick={()=>void pick()}><FolderPlus size={16}/>Добавить</button></div>
    <p className="quiet">Со следующего обхода эти папки не попадут в отчёт. Для защиты от удаления используй список защищённых папок.</p>
    {paths.map(path=><div key={path}><span>{path}</span>
      <button className="icon-button" aria-label={"Убрать исключение "+path} onClick={()=>save(paths.filter(p=>p!==path))}><X size={15}/></button></div>)}
    {error && <p className="error-text" role="alert">{error}</p>}
  </section>;
}

export function ScanQueue({paths, change, add, failures, dismiss}: {
  paths:string[]; change:(next:string[])=>void; add:()=>void; failures:string[]; dismiss:()=>void;
}) {
  return <section className="panel scan-jobs">
    <div><h2>В очереди · {paths.length}</h2>
      {!!paths.length && <button className="text-button" onClick={()=>change([])}>Очистить очередь</button>}
      <button className="text-button" onClick={add}><FolderPlus size={15}/>Добавить папки</button></div>
    {paths.map((path,i)=><div key={path}><span>{path}</span>
      {i>0 && <button className="icon-button" aria-label={"В начало очереди "+path} onClick={()=>change([path,...paths.filter(p=>p!==path)])}><ArrowUp size={15}/></button>}
      <button className="icon-button" aria-label={"Снять с очереди "+path} onClick={()=>change(paths.filter(p=>p!==path))}><X size={15}/></button></div>)}
    {failures.length>0 && <><div><h2>Не удалось просканировать</h2><button className="text-button" onClick={dismiss}>Скрыть</button></div>
      {failures.map((error,i)=><p key={i} className="error-text">{error}</p>)}</>}
  </section>;
}

export function RankedMap({items,total,onOpen,onMenu,selected}: {
  items:Entry[]; total:number; onOpen:(item:Entry)=>void; onMenu:OpenMenu; selected?:number;
}) {
  const top = items.filter(e=>e.bytes>0).sort((a,b)=>b.bytes-a.bytes).slice(0,12);
  return <div className="ranked-map" aria-label="До 12 крупнейших объектов" title="Длина полосы относительно крупнейшего объекта. Процент от объёма всей папки.">
    {!top.length && <p className="quiet">Здесь нет объектов с ненулевым размером</p>}
    {top.map(item=><button key={item.id} onClick={()=>onOpen(item)} onContextMenu={event=>onMenu(event,item)}
      aria-pressed={selected===item.id} title={item.path}>
      {item.directory ? <Folder size={15}/> : <File size={15}/>}<span>{item.name}</span>
      <i><i style={{background:classification(item.rule).color,width:100*item.bytes/top[0].bytes+"%"}}/></i>
      <strong>{size(item.bytes)}</strong><small>{total ? (100*item.bytes/total).toLocaleString("ru-RU",{maximumFractionDigits:1})+"%" : "—"}</small>
    </button>)}
  </div>;
}
