import { Channel, invoke } from "@tauri-apps/api/core";
import { api, demoHistory, demoSearch, desktop, pathKey, reportSource, type Entry, type Review, type Sample, type Scan } from "./data";

export const day = 86_400_000;
export type Analysis = {
  growth: {name:string; before:number; after:number; entry:Entry}[];
  previous: number | null;
  inactive: {entry:Entry; lastSeen:number}[];
  installers: {entry:Entry; newer:Entry}[];
  review: Review;
  limited:boolean;
};
export type Copies = {groups:Entry[][]; checked:number; skipped:number; limited:boolean};
export type Pictures = Copies & {previews:Map<number,string>};
export type Format = "html" | "csv" | "json";
export const analyticsApi = {
  load:(scanId:number,days:number)=>invoke<Analysis>("analyze_report",{scanId,days}),
  folders:(scanId:number,progress:(value:number)=>void)=>invoke<Copies|null>("duplicate_folders",{scanId,progress:new Channel(progress)}),
  save:(format:Format,data:string)=>invoke<string|null>("save_analytics",{format,data}),
};

export function demoAnalysis(days:number):Analysis {
  const entry=(id:number)=>demoSearch("",100).find(hit=>hit.entry.id===id)!.entry;
  const group=(id:number)=>({count:1,bytes:entry(id).bytes,files:[entry(id)]});
  return {
    growth:[{name:"Steam",entry:entry(2),after:entry(2).bytes,before:entry(2).bytes-8.6*1024**3}],
    previous:-1, limited:false, installers:[],
    inactive:days<=180 ? [{entry:entry(70),lastSeen:demoHistory[0].createdAt-230*day}] : [],
    review:{cache:group(81),temporary:group(82),installers:group(83),system:entry(4).bytes,
      leftovers:[],datesMissing:false,catalogIncomplete:false},
  };
}

// A burst of rescans on one day should not dominate the trend.
export function forecast(samples:Sample[],free:number|null) {
  const byDay=new Map<number, {stamp:number;used:number}>();
  for(const s of samples) {
    const key=Math.floor(s.stamp/day);
    if(s.used!==null && (byDay.get(key)?.stamp??-1)<s.stamp)byDay.set(key,{stamp:s.stamp,used:s.used});
  }
  const points=[...byDay.values()].sort((a,b)=>a.stamp-b.stamp);
  const last=points.at(-1)?.stamp??0;
  const recent=points.filter(p=>last-p.stamp<=30*day);
  const enough=recent.length>=3 && last-recent[0].stamp>=2*day;
  const slopes:number[]=[];
  if(enough) for(let i=0;i<recent.length;i++) for(let j=0;j<i;j++){
    const span=recent[i].stamp-recent[j].stamp;
    if(span>=day/2) slopes.push((recent[i].used-recent[j].used)*day/span);
  }
  slopes.sort((a,b)=>a-b);
  const n=slopes.length;
  const rate=n ? Math.round((slopes[Math.floor((n-1)/2)]+slopes[Math.floor(n/2)])/2) : null;
  const daysLeft=free===0 ? 0 : free!==null && rate!==null && rate>0 ? Math.ceil(free/rate) : null;
  return {points:recent,rate,free,daysLeft};
}

export const advice = {
  cache:["Кэш приложений","Низкий","Закрой приложения. Офлайн-данные после очистки могут потребовать повторной загрузки."],
  temporary:["Временные файлы","Средний","Проверь, завершены ли установки, загрузки и работа с документами."],
  installers:["Предыдущие версии","Средний","Сопоставлены номера версий в именах. Проверь, что новая версия подходит и откат не понадобится."],
  aged:["Другие старые установщики","Средний","Не менялись больше 30 дней. Проверь, доступна ли повторная загрузка."],
  inactive:["Давно без активности","Высокий","Дата доступа может обновляться с задержкой. Проверь содержимое и наличие резервной копии."],
  leftovers:["Возможные остатки программ","Высокий","Программа не найдена в каталоге Windows. Здесь могут остаться профили, лицензии и сохранения."],
} as const;
export type Bucket = keyof typeof advice;
export type Finding = {entry: Entry; note:string; related?:Entry};
export function summarize(data:Analysis,unavailable:(entry:Entry)=>boolean) {
  const seen=new Set<string>();
  const buckets: Record<Bucket,Finding[]>={cache:[],temporary:[],installers:[],aged:[],inactive:[],leftovers:[]};
  const add=(key:Bucket,item:Finding)=>{
    const e=item.entry;
    const path=pathKey(e.path);
    if(!unavailable(e) && !seen.has(path)){
      buckets[key].push(item);
      seen.add(path);
    }
  };
  // Reserve the newest installer even when it also exceeds the age threshold.
  data.installers.forEach(({newer})=>seen.add(pathKey(newer.path)));
  data.installers.forEach(({entry,newer})=>{
    if(!unavailable(newer))add("installers",{entry,related:newer,note:"Новее · "+newer.name});
    else seen.add(pathKey(entry.path));
  });
  for(const key of ["cache","temporary","installers"] as const)
    data.review[key].files.forEach(entry=>add(key==="installers"?"aged":key,{entry,note:""}));
  data.inactive.forEach(({entry,lastSeen})=>add("inactive",{entry,note:"Последняя активность · "+new Date(lastSeen).toLocaleDateString("ru-RU")}));
  data.review.leftovers.forEach(([name,entry])=>add("leftovers",{entry,note:name}));
  const groups=(Object.keys(buckets) as Bucket[]).map(key=>({
    key,items:buckets[key],bytes:buckets[key].reduce((n,f)=>n+f.entry.bytes,0),
  }));
  const limited=data.limited || [data.review.cache,data.review.temporary,data.review.installers].some(g=>g.count>g.files.length);
  const potential=groups.reduce((sum,g)=>sum+(g.key==="inactive" || g.key==="leftovers" ? 0 : g.bytes),0);
  return {groups,potential,limited};
}

type Signature = {rgb:Uint8ClampedArray; bits:boolean[]; aspect:number};
export function signature(rgb:Uint8ClampedArray,aspect:number):Signature{
  const bits:boolean[]=[];
  const light=(i:number)=>rgb[i]*3+rgb[i+1]*6+rgb[i+2];
  for(let y=0;y<8;y++)for(let x=0;x<8;x++){
    const i=(9*y+x)*4;
    bits.push(light(i)>light(i+4));
  }
  return {rgb,bits,aspect};
}
export function similar(a:Signature,b:Signature){
  if(Math.abs(Math.log(a.aspect/b.aspect))>.08)return false;
  let different=0,delta=0;
  for(let i=0;i<a.bits.length;i++) if(a.bits[i]!==b.bits[i] && ++different>7)return false;
  for(let i=0;i<a.rgb.length;i++) if(i%4!==3)delta+=Math.abs(a.rgb[i]-b.rgb[i]);
  return delta/(72*3)<18;
}

// Bound the decode before allocation. The backend already checks file signatures.
export function dimensions(data:Uint8Array):[number,number]{
  const v=new DataView(data.buffer,data.byteOffset,data.byteLength);
  if(data.length<24)return [0,0];
  if(data[0]===137)return [v.getUint32(16),v.getUint32(20)];
  if(data[0]===255){
    let i=2;
    while(i+9<data.length && data[i]===255){
      while(data[i]===255)i++;
      const marker=data[i++];
      if(marker===0xda || marker===0xd9 || i+7>data.length)break;
      const length=v.getUint16(i);
      if(length<2 || i+length>data.length)break;
      if([0xc0,0xc1,0xc2,0xc3,0xc5,0xc6,0xc7,0xc9,0xca,0xcb,0xcd,0xce,0xcf].includes(marker))
        return [v.getUint16(i+5),v.getUint16(i+3)];
      i+=length;
    }
  }
  if(data[0]===82 && data.length>=30){
    const type=String.fromCharCode(...data.slice(12,16));
    if(type==="VP8 ")return [v.getUint16(26,true)&16383,v.getUint16(28,true)&16383];
    if(type==="VP8L")return [1+(v.getUint16(21,true)&16383),1+((v.getUint32(21,true)>>>14)&16383)];
    if(type==="VP8X")return [1+v.getUint16(24,true)+(data[26]<<16),1+v.getUint16(27,true)+(data[29]<<16)];
  }
  return [0,0];
}

export async function comparePictures(scanId:number,signal:AbortSignal,progress:(n:number)=>void):Promise<Pictures|null>{
  const {items,limited}=await invoke<{items:Entry[];limited:boolean}>("photo_candidates",{scanId});
  const groups:{first:Signature;entries:Entry[]}[]=[];
  const previews=new Map<number,string>();
  const canvas=document.createElement("canvas");
  const ctx=canvas.getContext("2d",{willReadFrequently:true})!;
  let checked=0, skipped=0;
  for(const entry of items){
    if(signal.aborted)return null;
    try{
      const data=await api.preview(scanId,entry.id);
      if(signal.aborted)return null;
      const blob=new Blob([data]);
      const [width,height]=dimensions(new Uint8Array(data));
      if(!width||!height||width*height>48_000_000) {skipped++;progress(++checked);continue;}
      const image=await createImageBitmap(blob,{resizeWidth:144,resizeHeight:Math.max(1,Math.min(144,Math.round(144*height/width)))});
      try {
        if(signal.aborted)return null;
        canvas.width=9;canvas.height=8;
        ctx.fillStyle="#fff";ctx.fillRect(0,0,9,8);
        ctx.drawImage(image,0,0,9,8);
        const first=signature(ctx.getImageData(0,0,9,8).data,width/height);
        const found=groups.find(g=>similar(first,g.first));
        if(found) found.entries.push(entry); else groups.push({first,entries:[entry]});
        canvas.width=144;canvas.height=Math.max(1,Math.min(144,Math.round(144*image.height/image.width)));
        ctx.drawImage(image,0,0,144,canvas.height);
        previews.set(entry.id,canvas.toDataURL("image/jpeg",.7));
      } finally {image.close();}
    } catch {skipped++;}
    progress(++checked);
  }
  const matches=groups.filter(g=>g.entries.length>1).map(g=>g.entries);
  return {groups:matches,checked,skipped,limited,previews};
}

export function reportRows(scan:Scan, result:ReturnType<typeof summarize>, trend:ReturnType<typeof forecast>,
  data:Analysis,days:number,copies?:Copies,pictures?:Pictures){
  const rows:(string|number)[][]=[];
  const add=(section:string,name:string,bytes:number|string,path="",risk="",note="")=>rows.push([section,name,bytes,path,risk,note]);
  add("Отчёт",new Date(scan.createdAt).toISOString(),scan.bytes,reportSource(scan),"","Пропущено "+scan.skipped);
  add("Оценка","Можно проверить",result.potential,"","","Кэш, временные файлы и установщики. Оценка по отчёту.");
  add("Прогноз","Свободно",trend.free??"","","",trend.daysLeft===null?"Нет прогноза":"Дней до заполнения ≈ "+trend.daysLeft);
  if(trend.rate!==null)add("Прогноз","Изменение за сутки",trend.rate);
  for(const p of trend.points)add("Замеры",new Date(p.stamp).toISOString(),p.used);
  for(const g of data.growth)add("Прирост программ",g.name,g.after-g.before,g.entry.path,"","Было "+g.before+" Б, стало "+g.after+" Б");
  for(const g of result.groups)for(const {entry,note} of g.items){
    const [label,risk,why]=advice[g.key];
    add(label,entry.name,entry.bytes,entry.path,risk,[note,why].filter(Boolean).join(". "));
  }
  add("Охват","Каталог приложений","","","",data.review.catalogIncomplete?"Неполный каталог. Остатки программ не проверены.":"Учтены известные пути");
  add("Охват","Порог активности, дней "+days,"","","",result.limited?"Выборка ограничена":"По данным отчёта");
  for(const [kind,matches] of [["Одинаковые папки",copies],["Похожие изображения",pictures]] as const){
    add(kind,matches ? "Проверено "+matches.checked : "Проверка не запускалась","","","",matches ? "Пропущено "+matches.skipped+(matches.limited?" · есть ограничения":""):"");
    matches?.groups.forEach((group,i)=>group.forEach(e=>add(kind+" №"+(i+1),e.name,e.bytes,e.path,"Высокий","Сверь вручную перед очисткой.")));
  }
  return rows;
}

export function serialize(format:Format,rows:ReturnType<typeof reportRows>){
  const headers=["Раздел","Название","Байты","Путь","Риск","Пояснение"];
  if(format==="json")return JSON.stringify(rows.map(r=>Object.fromEntries(headers.map((key,i)=>[key,r[i]]))),null,2);
  if(format==="csv"){
    const cell=(value:number|string)=>{
      const s=typeof value==="string" && /^[\s\u0000-\u001f]*[=+\-@]/.test(value) ? "'"+value : String(value);
      return '"'+s.replaceAll('"','""')+'"';
    };
    return "\uFEFF"+[headers,...rows].map(row=>row.map(cell).join(";")).join("\r\n");
  }
  const escape=(s:string|number)=>String(s).replaceAll("&","&amp;").replaceAll("<","&lt;").replaceAll(">","&gt;").replaceAll('"',"&quot;");
  return '<!doctype html><html lang="ru"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Disk Inspector · Аналитика</title>'+
    '<style>body{font:15px/1.5 system-ui;margin:4%;color:#18232c}table{border-collapse:collapse;width:100%;overflow-wrap:anywhere}td,th{padding:10px;text-align:left;border-bottom:1px solid #d5dadf}th{background:#183846;color:white}tr:nth-child(even){background:#f4f7f8}td:nth-child(3){font-variant-numeric:tabular-nums}</style>'+
    '<h1>Disk Inspector · Аналитика</h1><table><thead><tr>'+headers.map(h=>"<th>"+h+"</th>").join("")+"</tr></thead><tbody>"+
    rows.map(row=>"<tr>"+row.map(v=>"<td>"+escape(v)+"</td>").join("")+"</tr>").join("")+"</tbody></table></html>";
}

export async function saveReport(format:Format,rows:ReturnType<typeof reportRows>){
  const content=serialize(format,rows);
  if(desktop)return analyticsApi.save(format,content);
  const a=document.createElement("a");
  a.href=URL.createObjectURL(new Blob([content],{type:"application/octet-stream"}));
  a.download="Disk-Inspector-demo."+format;
  a.click();
  setTimeout(()=>URL.revokeObjectURL(a.href),30000);
  return a.download;
}
