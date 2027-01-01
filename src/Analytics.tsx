import { useEffect, useRef, useState, type ReactNode } from "react";
import { ArrowUpRight, Brush, ChartNoAxesCombined, ChevronDown, Download, File, Folder, FolderSearch, Images, ListPlus, RefreshCw, ScanLine, TrendingUp } from "lucide-react";
import { api, count, desktop, pathKey, reportSource, scanDate, size, type Drive, type Entry, type Sample, type Scan } from "./data";
import { advice, analyticsApi, comparePictures, demoAnalysis, forecast, reportRows, saveReport, summarize, type Analysis, type Copies, type Format, type Pictures } from "./analysis-data";
import { demoTrend } from "./Insights";
import { Preview } from "./Preview";
import type { useCleanupQueue } from "./CleanupQueue";
import "./analytics.css";

type Props={
  reports:Scan[]; drives:Drive[]; active:Scan; visible:boolean; revision:string; blocked:boolean;
  queue:ReturnType<typeof useCleanupQueue>; moved:Set<string>; protectedBy:(path:string)=>string|undefined;
  busy:(value:boolean)=>void; notice:ReactNode; browse:()=>void;
  open:(report:Scan,entry:Entry,opener:HTMLElement)=>void;
};
type Job="folders"|"pictures";
const plural=new Intl.PluralRules("ru-RU");
function quantity(n:number,forms:[string,string,string]){
  const type=plural.select(n);
  return count(n)+" "+forms[type==="one"?0:type==="few"?1:2];
}
const shortDate=(stamp:number)=>new Date(stamp).toLocaleDateString("ru-RU",{day:"numeric",month:"short"});
const pluralDays=new Intl.NumberFormat("ru-RU",{style:"unit",unit:"day",unitDisplay:"long"});

function Trend({trend,volume}:{trend:ReturnType<typeof forecast>;volume:boolean}){
  const {rate,daysLeft,points,free}=trend;
  const min=Math.min(...points.map(p=>p.used)),max=Math.max(...points.map(p=>p.used));
  const first=points[0], last=points.at(-1);
  const coords=points.map(p=>[4+472*(p.stamp-first.stamp)/Math.max(1,last!.stamp-first.stamp),76-64*(p.used-min)/Math.max(1,max-min)]);
  const line=coords.map(p=>p.join(",")).join(" ");
  const label=!volume ? "Выбери диск" : free===null ? "Диск недоступен" : daysLeft===0 ? "Диск заполнен"
    : rate===null ? "Мало замеров" : rate<=0 ? "Нет прироста"
    : daysLeft!>730 ? "Больше двух лет" : "≈ "+pluralDays.format(daysLeft!);
  return <section className="panel forecast">
    <h2><TrendingUp size={17}/>До заполнения диска</h2>
    <div className="metric-line"><strong>{label}</strong>
      {rate!==null && <span>{rate>0?"+":rate<0?"−":""}{size(Math.abs(rate))} / день</span>}
    </div>
    {points.length>=2 && last && <>
      <svg viewBox="0 0 480 86" role="img" aria-label="Занятое место по дням" preserveAspectRatio="none">
        <defs><linearGradient id="space-fill" x1="0" x2="0" y1="0" y2="1">
          <stop stopColor="currentColor" stopOpacity=".25"/><stop offset="1" stopColor="currentColor" stopOpacity="0"/>
        </linearGradient></defs>
        <path d="M4 12H476M4 44H476M4 76H476" stroke="var(--line-strong)" strokeDasharray="3 5" opacity=".6"/>
        <polygon points={"4,85 "+line+" 476,85"} fill="url(#space-fill)"/>
        <polyline points={line} fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinejoin="round"/>
        {coords.map(([x,y],i)=><circle cx={x} cy={y} r={i===coords.length-1?4:2.4} fill="currentColor" key={points[i].stamp}>
          <title>{scanDate(points[i].stamp)+" · "+size(points[i].used)}</title></circle>)}
      </svg>
      <div className="trend-caption"><span>{shortDate(first.stamp)} · {size(first.used)}</span>
        <span>{shortDate(last.stamp)} · {size(last.used)}</span></div></>}
    <p>{!volume?"Для прогноза нужны отчёты по всему диску. Папки учитываются только при разборе файлов."
      : rate===null?"Нужны замеры в три разных дня с интервалом от первого до последнего хотя бы 48 часов."
      : "Оценка по изменению занятого места за последние 30 дней наблюдений."}</p>
  </section>;
}

export function Analytics(props:Props){
  const {reports,active,visible,revision,blocked,open,busy,notice,queue,moved,protectedBy}=props;
  const [chosen,setChosen]=useState(active.root);
  const roots=reports.filter((r,i)=>reports.findIndex(t=>t.root===r.root)===i);
  const report=roots.find(r=>r.root===chosen)??roots[0];
  const [section,setSection]=useState("files");
  const [days,setDays]=useState(180);
  const [retry,setRetry]=useState(0);
  const [loaded,setLoaded]=useState<{key:string;analysis:Analysis;samples:Sample[]}>();
  const [failure,setFailure]=useState("");
  const [status,setStatus]=useState("");
  const [job,setJob]=useState<Job>();
  const [progress,setProgress]=useState(0);
  const [copies,setCopies]=useState<Copies>();
  const [pictures,setPictures]=useState<Pictures>();
  const [preview,setPreview]=useState<Entry>();
  const [format,setFormat]=useState<Format>("html");
  const [saving,setSaving]=useState(false);
  const [limit,setLimit]=useState(15);
  const controller=useRef<AbortController|null>(null);
  const key=JSON.stringify([report?.id,revision,days,retry]);
  const result=loaded?.key===key?loaded:undefined;

  useEffect(()=>{
    if(!visible || !report || loaded?.key===key)return;
    let valid=true;
    setFailure("");setStatus("");
    void Promise.all(desktop ? [analyticsApi.load(report.id,days),api.samples(report.id)] as const :
      [Promise.resolve(demoAnalysis(days)),Promise.resolve(demoTrend())] as const)
      .then(([analysis,samples])=>{if(valid)setLoaded({key,analysis,samples});})
      .catch(e=>{if(valid)setFailure(String(e));});
    return ()=>{valid=false;};
  },[visible,key,loaded?.key]);

  useEffect(()=>{
    setCopies(undefined);setPictures(undefined);setPreview(undefined);
    return ()=>{controller.current?.abort();};
  },[report?.id,revision,retry]);

  if(!report)return <main className="main tools-main analytics"><h1 tabIndex={-1}>Аналитика</h1>
    <section className="panel tool-empty"><p>Для разбора нужен хотя бы один отчёт по диску или папке.</p>
      <button className="button primary" onClick={props.browse}><ScanLine size={16}/>К сканированию</button></section></main>;
  const source=reportSource(report);
  const drive=props.drives.find(d=>pathKey(d.path)===pathKey(source));
  const data=result?.analysis;
  const samples=result?.samples??[];
  const trend=forecast(samples,drive?.free??null);
  const reserved=new Set(queue.files.flatMap(f=>[pathKey(f.entry.path),pathKey(f.keeper??"")]));
  const unavailable=(e:Entry)=>!!protectedBy(e.path)||reserved.has(pathKey(e.path))||moved.has(report.id+":"+e.id);
  const summary=data && summarize(data,unavailable);
  const previous=reports.find(r=>r.id===data?.previous);
  const controlsBlocked=blocked||!!job||saving;

  async function compare(kind:Job){
    if(controlsBlocked || controller.current)return;
    const token=new AbortController();
    controller.current=token;
    setJob(kind);busy(true);setStatus("");setProgress(0);
    try{
      if(kind==="folders"){
        setCopies(undefined);
        const value=await analyticsApi.folders(report.id,setProgress);
        if(!token.signal.aborted && value)setCopies(value);
      }else{
        setPictures(undefined);
        const value=await comparePictures(report.id,token.signal,setProgress);
        if(!token.signal.aborted && value)setPictures(value);
      }
      if(token.signal.aborted)setStatus("Проверка остановлена.");
    }catch(e){setStatus(String(e));}
    finally{controller.current=null;setJob(undefined);busy(false);}
  }
  async function stop(){
    controller.current?.abort();
    if(job==="folders")try{await api.cancelDuplicates();}catch(e){setStatus(String(e));}
  }
  async function download(){
    if(!data || !summary || saving)return;
    setSaving(true);setStatus("");
    try{
      const path=await saveReport(format,reportRows(report,summary,trend,data,days,copies,pictures));
      if(path)setStatus("Сохранено · "+path);
    }catch(e){setStatus(String(e));}
    finally{setSaving(false);}
  }
  function link(e:Entry,detail=""){
    return <button className="analysis-link" title={e.path} onClick={event=>open(report,e,event.currentTarget)}>
      {e.directory?<Folder size={16}/>:<File size={16}/>}
      <span><strong>{e.name}</strong><small>{detail||e.path}</small></span><b>{size(e.bytes)}</b><ArrowUpRight size={14}/>
    </button>;
  }
  function comparisons(kind:Job,matches?:Copies){
    const folder=kind==="folders";
    const Icon=folder?FolderSearch:Images;
    return <section className="panel compare-block">
      <div><h2><Icon size={18}/>{folder?"Одинаковые папки":"Похожие изображения"}</h2>
        {job===kind ? <button className="button secondary" onClick={()=>void stop()}>Остановить · {count(progress)}</button> :
          <button className="button secondary" disabled={!desktop||controlsBlocked} onClick={()=>void compare(kind)}>
            {matches?"Повторить":"Проверить"}</button>}</div>
      <p>{folder?"Проверяются имена, структура и содержимое. До 256 папок, 50 000 объектов и 4 ГиБ чтения."
        :"До 400 крупных JPEG, PNG и WebP до 12 МиБ и 48 Мп каждый. Сравнение по цветам и контурам приблизительное."}</p>
      {matches && <><p role="status">Групп {count(matches.groups.length)} · проверено {count(matches.checked)} · пропущено {count(matches.skipped)}
        {matches.limited?" · показана часть выборки":""}</p>
        {matches.groups.map((group,i)=><div className="match-group" key={group[0].id}>
          <strong>Группа {i+1} · {count(group.length)} шт.</strong>
          {group.map(e=><div className="analysis-row" key={e.id}>
            {!folder && <button className="picture-button" title={"Предпросмотр "+e.name} onClick={()=>setPreview(e)}>
              <img src={pictures?.previews.get(e.id)} alt={e.name}/></button>}
            {link(e)}
          </div>)}
        </div>)}</>}
    </section>;
  }

  return <main className="main tools-main analytics">
    <div className="page-heading"><h1 tabIndex={-1}>Аналитика</h1>
      <div className="analytics-export">
        <select aria-label="Формат отчёта" value={format} onChange={e=>setFormat(e.target.value as Format)}>
          <option value="html">HTML</option><option value="csv">CSV</option><option value="json">JSON</option>
        </select>
        <button className="button secondary" disabled={!data||!!job||saving} title="Отчёт содержит имена файлов и полные пути" onClick={()=>void download()}>
          <Download size={16}/>{saving?"Сохраняю…":"Экспорт"}</button>
      </div>
    </div>
    <div className="analysis-source">
      <select aria-label="Источник аналитики" value={report.root} disabled={!!job||saving} title={source} onChange={e=>setChosen(e.target.value)}>
        {roots.map(r=><option key={r.id} value={r.root}>{reportSource(r)} · {scanDate(r.createdAt)}</option>)}
      </select>
      <button className="icon-button" disabled={controlsBlocked} title="Обновить анализ отчёта" aria-label="Обновить анализ отчёта" onClick={()=>setRetry(r=>r+1)}><RefreshCw size={16}/></button>
      <span className="quiet">Последний отчёт по пути · {quantity(report.files,["файл","файла","файлов"])}</span>
    </div>
    {notice}
    {status && <p className="analytics-message" role="status">{status}</p>}
    {failure && <p className="error-text" role="alert">{failure}</p>}
    {!data && !failure && <p role="status">Анализирую отчёт…</p>}
    {data && summary && <>
      <div className="analysis-metrics">
        <Trend trend={trend} volume={!!drive||trend.points.length>0}/>
        <section className="panel savings">
          <h2><Brush size={17}/>Можно освободить</h2>
          <div className="metric-line"><strong>{size(summary.potential)}</strong></div>
          <div className="savings-track">{summary.groups.slice(0,4).map(g=><i key={g.key} data-key={g.key}
            style={{width:100*g.bytes/(summary.potential||1)+"%"}}/>)}</div>
          <div className="savings-key">{summary.groups.slice(0,4).filter(g=>g.bytes>0).map(g=>
            <span key={g.key}><i data-key={g.key}/>{advice[g.key][0]} · {size(g.bytes)}</span>)}</div>
          <p>Оценка по файлам для проверки. Личные файлы, профили, совпадения и очередь очистки в неё не входят.</p>
        </section>
      </div>
      <div className="analysis-tabs">
        <div className="segmented">{[["files","Разбор файлов"],["growth","Рост программ"],["matches","Совпадения"]].map(([key,title])=>
          <button key={key} aria-pressed={section===key} onClick={()=>setSection(key)}>{title}{job && key==="matches" && <span className="scan-spinner"/>}</button>)}</div>
        {section==="files" && <label>Без активности
          <select aria-label="Дней без активности" value={days} disabled={!!job} onChange={e=>setDays(Number(e.target.value))}>
            {[90,180,365].map(n=><option value={n} key={n}>{n} дней</option>)}
          </select></label>}
      </div>
      {section==="files" && <>
        <section className="panel analysis-groups">
          {summary.groups.map(({key,items,bytes})=>{
            const [label,risk,why]=advice[key];
            const high=key==="inactive"||key==="leftovers";
            return <details key={key}>
              <summary><ChevronDown size={16}/><span><strong>{label}</strong><small>{quantity(items.length,["объект","объекта","объектов"])}</small></span>
                <span className="risk" data-risk={risk}>{risk} риск</span><b>{size(bytes)}</b></summary>
              <p>{why}{key==="inactive" && " Проверяются до 256 крупных файлов от 1 МиБ."}
                {key==="leftovers" && data.review.catalogIncomplete && " Список программ неполный, поиск остатков недоступен."}</p>
              {!items.length && <p className="quiet">В выборке нет подходящих объектов.</p>}
              {items.slice(0,limit).map(({entry,note,related})=><div key={entry.id} className="analysis-row">
                {link(entry,note)}
                {related && <button className="text-button" title={related.path} onClick={e=>open(report,related,e.currentTarget)}>Новая версия</button>}
                {!high && <button className="icon-button" disabled={controlsBlocked||queue.busy} title="В очередь очистки"
                  aria-label={"В очередь очистки "+entry.name} onClick={()=>void queue.stage(report.id,entry,source)}><ListPlus size={18}/></button>}
              </div>)}
              {items.length>limit && <button className="text-button" onClick={()=>setLimit(n=>n+25)}>Показать ещё</button>}
            </details>;
          })}
        </section>
        {summary.limited && <p className="quiet">Показана ограниченная выборка. В оценку вошли только перечисленные файлы.</p>}
      </>}
      {section==="growth" && <section className="panel app-growth">
        <h2><ChartNoAxesCombined size={17}/>Где вырос объём</h2>
        <p>{previous ? scanDate(previous.createdAt)+" → "+scanDate(report.createdAt)+". Сравниваются папки из текущего каталога программ, доступные в обоих отчётах. Общие пути исключены."
          :"Для сравнения нужны два разных отчёта по этому пути."}</p>
        {previous && (previous.skipped>0||report.skipped>0) && <p>В отчётах есть пропуски. Часть разницы может быть связана с изменением охвата.</p>}
        {data.review.catalogIncomplete && <p>Каталог программ неполный.</p>}
        {previous && !data.growth.length && <p>Роста по сопоставимым папкам не найдено.</p>}
        {data.growth.map(g=><button key={g.entry.id} onClick={e=>open(report,g.entry,e.currentTarget)} title={"Открыть крупнейшую папку · "+g.entry.path}>
          <span><strong>{g.name}</strong><small>{size(g.before)} → {size(g.after)}</small></span>
          <i><i style={{width:100*(g.after-g.before)/(data.growth[0].after-data.growth[0].before)+"%"}}/></i>
          <b>+{size(g.after-g.before)}</b><ArrowUpRight size={16}/>
        </button>)}
      </section>}
      {section==="matches" && <>
        <p className="quiet">Сверь файлы вручную. Даже полная копия может быть нужна для резервного хранения.
          {!desktop && " Проверка содержимого доступна в приложении Windows."}</p>
        {comparisons("folders",copies)}{comparisons("pictures",pictures)}
      </>}
    </>}
    {preview && <Preview entry={preview} scanId={report.id} close={()=>setPreview(undefined)}/>}
  </main>;
}
