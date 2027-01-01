import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download, FolderInput, Upload } from "lucide-react";

type Profile = { stable:boolean;available:boolean;active:boolean;next:boolean;imported:boolean;scans:number;
  settings:string|null;folders:string[];warning:string|null };
type Backup = { format:"disk-inspector-settings-v1"; preferences:Record<string,string>; folders:string[] };
const profile=(action:string,paths?:string[])=>invoke<Profile>("history_profile",{action,paths});
const prefix="disk-inspector.";
const keys=["theme","effects","chart","scan-load","scan-usn","check-updates-on-start","favorite-paths",
  "large-map","accent","exclusions","folded","cleanup-profile"];
function read():Record<string,string>{
  return Object.fromEntries(keys.flatMap(key=>{
    const value=localStorage.getItem(prefix+key);
    return value==null?[]:[[key,value]];
  }));
}
function validate(data:Backup){
  const invalid=new Error("Проверь формат резервной копии Disk Inspector.");
  if(data?.format!=="disk-inspector-settings-v1" || !data.preferences || typeof data.preferences!=="object"
    || Array.isArray(data.preferences) || !Array.isArray(data.folders) || data.folders.some(path=>typeof path!=="string"))throw invalid;
  for(const [key,value] of Object.entries(data.preferences)){
    if(!keys.includes(key)||typeof value!=="string")throw invalid;
    if(["favorite-paths","exclusions","cleanup-profile"].includes(key)){
      const list=JSON.parse(value);
      if(!Array.isArray(list)||list.some(v=>typeof v!=="string")) throw invalid;
    }else if(key==="accent"?value!==""&&!/^#[a-f0-9]{6}$/i.test(value):!/^[\w-]{1,48}$/.test(value))throw invalid;
  }
  return data;
}

export function ProfileSettings({folders,disabled,refresh}:{folders:string[];disabled:boolean;refresh:()=>void}){
  const [state,setState]=useState<Profile>();
  const [busy,setBusy]=useState(false);
  const [message,setMessage]=useState("");
  const [error,setError]=useState("");
  const [preview,setPreview]=useState<{data:Backup;legacy?:Profile}>();
  const [restart,setRestart]=useState(false);
  const dialog=useRef<HTMLDialogElement>(null);
  useEffect(()=>{void profile("status").then(setState).catch(e=>setError(String(e)));},[]);
  const locked=busy||disabled||restart;
  async function run(task:()=>Promise<void>){
    if(locked)return;
    setError("");setMessage("");setBusy(true);
    try{await task();}catch(e){setError(String(e));}finally{setBusy(false);}
  }
  async function save(){
    const data:Backup={format:"disk-inspector-settings-v1",preferences:read(),folders};
    const path=await invoke<string|null>("transfer_settings",{data:JSON.stringify(data,null,2)});
    if(path)setMessage("Копия сохранена · "+path);
  }
  async function inspect(legacy:boolean){
    if(legacy){
      const source=await profile("inspect");
      const data=validate({format:"disk-inspector-settings-v1",preferences:JSON.parse(source.settings || "{}"),folders:source.folders});
      setPreview({data,legacy:source});
    }else{
      const data=await invoke<string|null>("transfer_settings",{data:null});
      if(!data)return;
      setPreview({data:validate(JSON.parse(data))});
    }
    dialog.current?.showModal();
  }
  async function apply(){
    if(!preview)return;
    const before=read();
    try{
      for(const [key,value] of Object.entries(preview.data.preferences))localStorage.setItem(prefix+key,value);
      if(preview.legacy && !state?.imported) setState(await profile("copy",preview.data.folders));
      else await invoke("merge_protection",{paths:preview.data.folders});
      setRestart(true);
      refresh();
    }catch(e){
      for(const key of Object.keys(preview.data.preferences)){
        if(before[key]==null)localStorage.removeItem(prefix+key);
        else localStorage.setItem(prefix+key,before[key]);
      }
      throw e;
    }
  }
  return <section className="panel preferences-transfer">
    <h2>Резервная копия и перенос</h2>
    <p>В JSON сохраняются оформление, параметры сканирования, избранное, профиль очистки и пути защищённых папок. Храни файл в надёжном месте.</p>
    <div><button className="button secondary" disabled={locked} onClick={()=>void run(save)}><Download size={15}/>Сохранить JSON</button>
      <button className="button secondary" disabled={locked} onClick={()=>void run(()=>inspect(false))}><Upload size={15}/>Загрузить JSON</button></div>
    {state && !state.stable && <><h3>История сканов 1.5.0</h3>
    <p>{state?.imported ? (state.active?"Открыта отдельная копия истории 1.5.0.":"Открыта исходная история 2.0.") :
      "Закрой версию 1.5.0 перед переносом. История будет скопирована отдельно. Исходные отчёты обеих версий сохранятся."}</p>
    <div>{state?.available && <button className="button secondary" disabled={locked} onClick={()=>void run(()=>inspect(true))}>
      <FolderInput size={16}/>{state.imported?"Настройки из 1.5.0":"Перенести из 1.5.0"}</button>}
      {state && !state.imported && !state.available && <span className="quiet">Стандартный профиль 1.5.0 не найден.</span>}
      {state?.imported && <button className="button secondary" disabled={locked} onClick={()=>void run(async()=>{
        setState(await profile(state.next?"original":"imported"));
      })}>{state.next?"Выбрать историю 2.0":"Выбрать копию 1.5.0"}</button>}</div></>}
    {busy && <p role="status">Работаю с профилем…</p>}
    {message && <p role="status">{message}</p>}
    {error && <p role="alert" className="error-text">{error}</p>}
    {(restart || (state && state.active!==state.next)) && <p className="notice">Закрой и снова открой приложение, чтобы применить изменения.</p>}
    <dialog ref={dialog} className="uninstall-dialog">
      <h2>Применить настройки?</h2>
      {preview?.legacy && !state?.imported && <p>Отчётов для копирования · {preview.legacy.scans}. Для копии потребуется дополнительное место на диске.</p>}
      <p>Заменяемых параметров · {Object.keys(preview?.data.preferences??{}).length}. Папок для добавления в защиту · {preview?.data.folders.length}.</p>
      <p>Существующая защита сохранится. Новые папки будут защищены сразу. Остальные настройки применятся после перезапуска.</p>
      {preview?.legacy?.warning && <p>{preview.legacy.warning}</p>}
      <div className="dialog-actions"><button autoFocus className="button secondary" onClick={()=>dialog.current?.close()}>Отмена</button>
        <button className="button primary" disabled={locked} onClick={()=>{dialog.current?.close();void run(apply);}}>Применить</button></div>
    </dialog>
  </section>;
}
