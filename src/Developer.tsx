import { useState, useEffect } from "react";
import { ArrowUpRight, Boxes, ChevronDown, Code2, Database, Folder, Search, ShieldCheck } from "lucide-react";
import { api, count, demoSearch, desktop, reportSource, scanDate, size, type Entry, type Project, type Scan } from "./data";

const advice: Record<string, [string,string,string]> = {
  dotnet: ["Visual Studio · bin и obj", "Сборка", "Повторная сборка заново создаст обычные результаты компиляции. Проверь, нет ли вручную добавленных данных."],
  visual: ["Visual Studio · .vs", "Настройки", "Здесь хранятся локальные настройки решений и индексы. Закрой Visual Studio перед изменениями."],
  nuget: ["NuGet", "Пакеты", "Для восстановления пакетов потребуется доступ к исходным репозиториям."],
  node: ["JavaScript · node_modules", "Пакеты", "Перед переустановкой зависимостей проверь манифест проекта, файл блокировки и локальные правки."],
  npm: ["npm, Yarn и pnpm", "Кэш", "Проверь, используется ли хранилище для автономной установки или другими проектами."],
  venv: ["Python · .venv", "Окружение", "Проверь, что зависимости зафиксированы и внутри окружения нет исходного кода."],
  python: ["Python · __pycache__", "Кэш", "Интерпретатор создаёт кэш байткода при выполнении исходных файлов."],
  rust: ["Rust · target", "Сборка", "Артефакты можно собрать повторно. Проверь вручную добавленные файлы и длительность следующей сборки."],
  cargo: ["Cargo", "Пакеты", "В кэше могут быть зависимости из приватных репозиториев и локальные изменения."],
  gradle: ["Gradle", "Настройки", "Кроме кэша здесь могут храниться параметры, сценарии и учётные данные. Проверь содержимое вручную."],
  android: ["Android SDK", "Инструменты", "Управляй версиями платформ и образами через SDK Manager в Android Studio."],
  emulator: ["Эмуляторы Android", "Данные", "Виртуальные устройства могут содержать пользовательские данные. Используй Device Manager."],
  docker: ["Docker Desktop", "Виртуальный диск", "В файле могут храниться тома, контейнеры и базы данных. Управляй ими через Docker Desktop."],
  wsl: ["WSL · Linux", "Виртуальный диск", "Это может быть вся файловая система дистрибутива. Сделай резервную копию перед изменениями через WSL."],
};

const sum = (items: Project[]) => items.reduce((n, item) => n + item.entry.bytes, 0);
const samples = () => demoSearch("",100).filter(x=>[60,61,62,63].includes(x.entry.id))
  .map(({entry})=>({entry,kind:({60:"node",61:"rust",62:"dotnet",63:"docker"} as Record<number,string>)[entry.id]}));

export function Developer({ reports, active, visible, open, browse, protectedBy }: { visible: boolean; reports: Scan[]; active: Scan;
  open: (report: Scan, entry: Entry, opener: HTMLElement) => void; browse: () => void; protectedBy: (path:string) => string | undefined }) {
  const [chosen,setChosen]=useState(active.id);
  useEffect(()=>setChosen(active.id),[active.id]);
  const [query,setQuery]=useState("");
  const [data,setData]=useState<{ id:number; items:Project[]; error?:string }>();
  const [limits,setLimits]=useState<Record<string,number>>({});
  const report=reports.find(r=>r.id===chosen) ?? reports[0];
  const id=report?.id;
  useEffect(()=>{
    if (!visible || id == null || data?.id===id && !data.error) return;
    let valid=true;
    setLimits({});
    void (desktop ? api.projects(id) : Promise.resolve(samples())).then(items=>{
      if(valid) setData({id,items});
    }).catch(e=>{if(valid) setData({id,items:[],error:String(e)});});
    return ()=>{valid=false;};
  },[id,visible]);
  const result=data?.id===id ? data : null;
  const items=(result?.items??[]).filter(p=>(advice[p.kind]?.[0]+" "+p.entry.path).toLowerCase().includes(query.trim().toLowerCase()));
  const groups=Object.entries(advice).map(([kind,info])=>{
    const files=items.filter(p=>p.kind===kind);
    return {kind, info, files, bytes:sum(files)};
  }).filter(g=>g.files.length).sort((a,b)=>b.bytes-a.bytes);
  const total=sum(items);
  return <main className="main tools-main developer">
    <div className="page-heading app-page-heading"><div><h1>Разработка</h1><p>Сборки, зависимости и виртуальные диски</p></div>
      {report && <select aria-label="Отчёт для анализа разработки" className="review-select" value={report.id}
        onChange={e=>{setChosen(Number(e.target.value));setQuery("");}}>
        {reports.map(s=><option key={s.id} value={s.id}>{reportSource(s)} · {scanDate(s.createdAt)}</option>)}
      </select>}
    </div>
    {!report ? <div className="panel tool-empty"><p>Для анализа нужен отчёт по диску или папке с проектами.</p>
      <button className="button primary" onClick={browse}>К сканированию</button></div> : !result ? <p role="status">Ищу проекты в отчёте…</p> :
      result.error ? <p className="notice error" role="alert">{result.error}</p> : <>
        <section className="panel dev-overview">
          <div className="review-bar"><div><small>Учтено по отчёту</small><strong>{size(total)}</strong></div>
            <label className="search"><Search size={16}/><input aria-label="Фильтр по технологии или пути" placeholder="Технология или путь" type="search" value={query} onChange={e=>setQuery(e.target.value)}/></label>
          </div>
          {total>0 && <div className="dev-meter">{groups.map((g,i)=><span key={g.kind} style={{width:100*g.bytes/total+"%",background:palette[i%palette.length]}} title={g.info[0]+" · "+size(g.bytes)}/>)}</div>}
          <p className="quiet">Вложенные папки учитываются один раз. В сумму входят и данные, которые стоит сохранить.</p>
        </section>
        {!groups.length ? <div className="panel tool-empty">{query ? "Совпадений нет." : "В отчёте не найдены известные каталоги разработки."}</div> :
        <section className="panel dev-groups">{groups.map(({kind,files,bytes,info:[title,label,tip]},i)=>{
          const Icon = ["docker","wsl"].includes(kind) ? Database : label === "Пакеты" ? Boxes : Code2;
          const limit=limits[kind]??40;
          return <details key={kind} className="review-group">
            <summary><Icon size={20} style={{color:palette[i%palette.length]}}/><span><strong>{title}</strong><small>{label} · объектов {count(files.length)}</small></span>
              <b>{size(bytes)}</b><ChevronDown size={16}/></summary>
            <p className="review-hint">{tip}</p>
            {files.slice(0,limit).map(({entry})=><button key={entry.id} className="dev-item tool-row-object" onClick={e=>open(report,entry,e.currentTarget)}>
              {protectedBy(entry.path)? <ShieldCheck size={16} aria-label="Защищено"/> : entry.directory ? <Folder size={16}/> : <Database size={16}/>}
              <span><strong>{entry.directory ? entry.path.split(/[\\/]/).at(-2) || entry.name : entry.name}</strong><code>{entry.path}</code></span>
              <b>{size(entry.bytes)}</b><ArrowUpRight size={16}/></button>)}
            {files.length>limit && <button className="text-button" onClick={()=>setLimits({...limits,[kind]:limit+40})}>Показать ещё</button>}
          </details>;
        })}</section>}
      </>}
  </main>;
}
const palette=["var(--accent)","#6dada2","#7d9ecc","#b78daa","#c4a675","#779194"];
