// Run with node --test tests/ui.test.cjs. No browser or robot required.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");
const source = name => fs.readFileSync(path.join(__dirname, "../src/game", name), "utf8");
const noop = () => {};

function panel(fetch = async () => {}) {
  const callbacks = {}, events = {}, timers = {}, downloads = [];
  const nodes = new Map();
  const canvas = new Proxy({createRadialGradient: () => ({addColorStop:noop})},
    {get: (c, name) => c[name] || noop});
  for (const match of source("index.html").matchAll(/id="([^"]+)"/g)) {
    nodes.set(match[1], {
      style:{setProperty:noop}, classList:{toggle:noop}, addEventListener:noop,
      getContext:()=>canvas, clientWidth:620, clientHeight:320, value:"0",
    });
  }
  for (let i=0; i<6; i++) nodes.set("m"+i, {});
  const get = id => nodes.get(id);
  const listen = (key, callback) => {events[key] = callback};
  const context = vm.createContext({
    window:{addEventListener:listen},
    document:{getElementById:get, addEventListener:listen, createElement:()=>({click:noop})},
    fetch, AbortSignal, Blob, devicePixelRatio:1, performance:{now:()=>100},
    URL:{createObjectURL:blob=>downloads.push(blob)}, setTimeout:noop,
    setInterval:(fn, ms)=>{timers[ms]=fn},
    EventSource:class {
      constructor(){callbacks.sse=this}
      addEventListener(key, fn){callbacks[key]=fn}
      close(){}
    }
  });
  for (const file of ["input.js","ui.js"]) vm.runInContext(source(file),context,{filename:file});
  const setup = kind => callbacks.setup({data:JSON.stringify({kind})});
  const frame = (overrides={}) => callbacks.sse.onmessage({data:JSON.stringify({
    phase:"Aim",home_stage:"Idle",ready:true,hold:0,pad:{ry:0},mode:{id:0},pos:[0,0,0],
    measured:[0,0,0],base_mm:[0,0,0],angle:0,deliveries:0,requested:[0,0],target:[0,0],
    queued:[0,0],command:[0,0,0,0,0,0],stats:{seconds:0,brakes:0,reversals:0},
    horizontal_limit_mm_s:100,vertical_limit_mm_s:30,elapsed:0.1,...overrides
  })});
  const key = (name, code) => events[name]({code,target:{tagName:"BODY"},preventDefault:noop});
  return {get, setup, frame, key, timers, events, downloads, disconnect: callbacks.sse.onerror};
}

test("no empty reference or frozen sample before first frame or after reconnect", () => {
  const {get,setup,frame,disconnect} = panel();
  setup("keyboard");
  get("engine").onclick();
  for (let i=0; i<2; i++) {
    for (const id of ["capture","pause","csv"]) {
      assert.equal(get(id).disabled,true);
      get(id).onclick();
    }
    frame();
    assert.equal(get("capture").disabled,false);
    assert.match(get("liveMode").textContent,/标准/);
    get("capture").onclick();
    get("pause").onclick();
    frame({mode:{id:5}});
    assert.match(get("liveMode").textContent,/已冻结/);
    get("pause").onclick();
    assert.match(get("liveMode").textContent,/泥沼/);
    disconnect();
    setup("keyboard");
  }
});

test("only newest keyboard state follows a blocked POST; H never sends live input", async () => {
  const urls = [];
  let resolve;
  const {setup,events,key,timers} = panel(url=>{
    urls.push(url);
    return new Promise(done=>{resolve=done});
  });
  setup("keyboard");
  key("keydown","KeyH");
  timers[160]();
  timers[160]();
  events.blur();
  assert.deepEqual(urls,["/keys/524288"]);
  resolve();
  await new Promise(done=>setImmediate(done));
  assert.deepEqual(urls,["/keys/524288","/keys/0"]);
  resolve();
  await new Promise(done=>setImmediate(done));
  setup("live");
  key("keydown","KeyH");
  assert.equal(urls.length,2);
});

test("home labels, telemetry and appended CSV columns keep round data", async () => {
  const {get,setup,frame,downloads} = panel();
  setup("pad");
  get("plus").onclick();
  frame({pad:{a:true},hold:0.3});
  assert.equal(get("phase").textContent,"准备回原点");
  frame({phase:"Homing",home_stage:"Horizontal",pos:[0.03,-0.04,0.]});
  assert.equal(get("phase").textContent,"正在水平返回");
  assert.equal(get("homeXY").textContent,"50.0 mm");
  get("engine").onclick();
  assert.match(get("labstate").innerHTML,/正在水平返回/);
  frame({home_stage:"Arrived"});
  assert.equal(get("score").textContent,1);
  get("csv").onclick();
  const [header,,moving] = (await downloads[0].text()).split("\n");
  assert.match(header,/,delay_ms,simulated_loss,home_stage,home_distance_mm$/);
  assert.equal(header.split(",").length,moving.split(",").length);
  assert.match(moving,/,Horizontal,50\.0000$/);
});

test("return keeps the grip visible and shows the active speed axis until stopped", () => {
  const {get,setup,frame} = panel();
  setup("keyboard");
  frame({phase:"Homing",home_stage:"Raising",carrying:true,measured:[0,0,0.023]});
  assert.equal(get("grip").textContent,"夹持中");
  assert.equal(get("spd").textContent,"23.0");
  assert.match(get("speedlabel").textContent,/升降速度.*30/);
  assert.match(get("homeKey").textContent,/空格/);
  frame({phase:"Homing",home_stage:"Horizontal",measured:[0.03,0.04,0]});
  assert.equal(get("spd").textContent,"50.0");
  assert.match(get("speedlabel").textContent,/水平速度.*100/);
  frame({phase:"Stop",done:true,reason:"停止并退出"});
  assert.equal(get("link").textContent,"已结束");
  assert.equal(get("homeKey").textContent,"会话结束");
  assert.equal(get("csv").disabled,false);
});
