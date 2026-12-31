import { useState, useEffect, useRef } from "react";
import { X } from "lucide-react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { api, desktop, size, type Entry } from "./data";

export function previewType(file: Entry) {
  if (file.directory || ["windows", "system-file", "cloud", "recycle"].includes(file.rule)) return;
  if (/\.(png|jpe?g|gif|webp)$/i.test(file.name)) return "image";
  if (/\.(webm|mp4|mov|m4v)$/i.test(file.name)) return "video";
  if (/\.(txt|log|md|json|xml|csv|toml|ini|yaml|yml|rs|ts|js|cs|py|css|html)$/i.test(file.name)) return "text";
}

export function Preview({scanId, entry, close}: {scanId:number; entry:Entry; close:()=>void}) {
  const panel = useRef<HTMLDialogElement>(null);
  const [src,setSrc] = useState("");
  const [error,setError] = useState("");
  const [snippet,setSnippet] = useState<{text:string;truncated:boolean}>();
  const kind=previewType(entry);
  useEffect(()=>{
    panel.current?.showModal();
    let valid=true;
    async function read() {
      if (!desktop) {setError("Просмотр доступен для файлов из отчёта на компьютере.");return;}
      if (kind==="video") {
        setSrc(convertFileSrc(scanId+"-"+entry.id,"inspector-video"));
      } else if (kind==="text") {
        const text=await api.text(scanId,entry.id);
        if(valid) setSnippet(text);
      } else if (kind==="image") {
        const bytes=new Uint8Array(await api.preview(scanId,entry.id));
        if(!valid) return;
        let encoded="";
        for(let i=0;i<bytes.length;i+=8192) encoded+=String.fromCharCode(...bytes.subarray(i,i+8192));
        const format=bytes[0]===255?"jpeg":bytes[0]===137?"png":bytes[0]===71?"gif":"webp";
        setSrc("data:image/"+format+";base64,"+btoa(encoded));
      } else setError("Для этого формата нет предпросмотра.");
    }
    void read().catch(e=>{if(valid)setError(String(e));});
    return ()=>{valid=false;};
  },[scanId,entry.id,kind]);
  return <dialog className="uninstall-dialog copy-preview" ref={panel} onClose={close} aria-label="Предпросмотр">
    <div className="preview-heading"><div><strong>{entry.name}</strong><p className="quiet">{size(entry.logicalBytes)} · {entry.path}</p></div>
      <button className="icon-button" autoFocus aria-label="Закрыть" onClick={()=>panel.current?.close()}><X size={18}/></button></div>
    {error ? <p role="alert">{error}</p> : snippet ?
      <>{snippet.truncated && <p className="quiet">Первые 64 КиБ текста</p>}<pre tabIndex={0}>{snippet.text || "Пустой файл"}</pre></>
      : !src ? <p role="status">Открываю…</p> : kind==="video" ?
      <video src={src} controls preload="metadata" onError={()=>setError("Видео недоступно или этот кодек не поддерживается в WebView2.")}/> :
      <img alt={entry.name} src={src} onError={()=>setError("Не удалось открыть изображение.")}/>}
  </dialog>;
}
