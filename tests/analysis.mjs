import assert from "node:assert/strict";
import {createServer} from "vite";

const server = await createServer({configFile:false, server:{middlewareMode:true,ws:false,hmr:false,watch:null},optimizeDeps:{noDiscovery:true}});
try {
  const {dimensions,forecast,day,summarize,serialize,similar,signature} = await server.ssrLoadModule("/src/analysis-data.ts");
  const point=(d,n)=>({stamp:d*day,used:n,bytes:n});
  const series=[point(1,10),point(1.1,10),point(2,20),point(3.1,30),point(4.1,40)];
  assert.equal(forecast(series,200).daysLeft,20);
  assert.equal(forecast(series.slice(0,3),200).daysLeft,null);
  assert.equal(forecast([point(1,30),point(2,20),point(3,10)],200).daysLeft,null);
  assert.equal(forecast(series,null).daysLeft,null);
  assert.equal(forecast(series,0).daysLeft,0);
  assert.equal(forecast(series.map(s=>({...s,used:null})),100).rate,null);

  const old={path:"C:\Test\Setup-1.0.exe",bytes:120},latest={path:"C:\Test\Setup-2.0.exe",bytes:195};
  const empty={files:[],count:0};
  const data={installers:[{entry:old,newer:latest}], inactive:[{entry:{...old,path:"user"},lastSeen:100}],
    review:{cache:empty,temporary:empty,installers:{count:2,files:[old,latest]},leftovers:[]}};
  assert.equal(summarize(data,()=>false).potential,120);
  assert.equal(summarize(data,e=>e===old).potential,0);
  assert.equal(summarize(data,e=>e===latest).potential,0);

  const sample=new Uint8Array(30);
  sample[0]=137; sample[19]=74;sample[23]=32;
  assert.deepEqual(dimensions(sample),[74,32]);
  assert.deepEqual(dimensions(new Uint8Array([255,216,255,192,0,17,8,0,21,0,42,...new Array(20).fill(0)])),[42,21]);
  const color=n=>signature(new Uint8ClampedArray(288).fill(n),1);
  assert(similar(color(200),color(201)));
  assert(!similar(color(0),color(255)));
  assert(!similar(color(20),{...color(20),aspect:1.75}));
  const rows=[["=1+1","<img src=x>",1,'x;"','@foo',"строка"]];
  assert(serialize("csv",rows).includes("'=1+1"));
  assert(serialize("csv",rows).includes("'@foo"));
  assert(!serialize("html",rows).includes("<img src=x>"));
  assert.equal(JSON.parse(serialize("json",rows))[0]["Путь"],'x;"');
  console.log("PASS forecast, cleanup estimate, versions, image signatures, report escaping");
} finally { await server.close(); }
