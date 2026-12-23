"use strict";
const $=id=>document.getElementById(id);
const txt=(id,value)=>{if($(id).textContent!==String(value))$(id).textContent=value};
const html=(id,value)=>{if($(id)._last!==value){$(id).innerHTML=value;$(id)._last=value}};
const modes=[
 ["标准","直接跟随","比例映射","v = K u","左摇杆直接给出目标速度，作为其他六档的对照。","#008977","M1 23H23V5H79V23H99"],
 ["冰面","提前收杆","一阶惯性","T dv/dt + v = K u","回中后仍会滑行。挑战 T = 0.5 s，辅助回中 T = 0.2 s。","#3175ba","M1 23H11C18 1 40 4 52 4C58 22 76 23 99 23"],
 ["弹簧","随速回摆","变阻尼弹簧","x″ + 2ζΩx′ + Ω²x = 0","松杆时移动越快，回摆越大。想停得准，先慢慢收杆。辅助档收稳更快。","#9260bd","M1 24C11 24 13 -6 25 5S37 23 47 15 58 8 68 12 78 13 99 12"],
 ["太空","反推制动","双积分与阻尼","dv/dt = K u − b v","满推加速度 12 mm/s²。挑战 b = 0，辅助 b = 2 /s，回中漂移上限 1.5 s。","#d88029","M1 23H13L38 5H80L97 23"],
 ["延迟","预判动作","纯滞后","v(t) = K u(t − 0.3)","水平输入延迟 300 ms。辅助显示队列中的预计位移，不含额外制动距离。","#bb5478","M1 23H36V5H76V23H99"],
 ["重载","持续推动","过阻尼响应","Ω² / (s² + 2ζΩs + Ω²)","Ω = 8 rad/s，挑战 ζ = 2，辅助 ζ = 1。比较起步到达目标的时间。","#507288","M1 23C25 23 28 5 99 5"],
 ["共振","感受节奏","受迫振动","Ω² / (s² + 2ζΩs + Ω²)","Ω = 8 rad/s，挑战 ζ = 0.2，辅助 ζ = 0.7。比较小幅往复时的振幅。","#008f8d","M1 14Q8 9 15 14T28 14Q36 1 43 14T58 14Q66 -9 73 14T88 14Q93 5 99 14"]
];
const names={live:"实机 · Xbox",keyboard:"离线 · 键盘",pad:"离线 · Xbox"};
let kind="",f,last=0,history=[],frozen=null,reference=null,engineering=false,wasClosed=false;
const liftRow=["上升 / 下降","RS ↑ ↓","R / F"], handRow=["长按合爪 / 开爪","B / Y","K / L"];
const fine=["按住微调","LB","Shift"],brake=["制动","RB","空格"],move=["水平移动","LS","WASD"],turn=["调整朝向","LT / RT","U / O"];
const rows=[move,liftRow,turn,handRow,fine,brake,["选模式","十字键左右","← / →"],["辅助 / 挑战","十字键上下","↑ / ↓"],["确认 / 取消","Menu / View","Enter / 退格"],["停止并退出","X","X"]];
html("mapping",[["操作","Xbox","离线键盘"],...rows].map(r=>'<div class="row">'+r.map(v=>'<span>'+v+'</span>').join("")+'</div>').join(""));
$("help").onclick=()=>$("manual").showModal();
$("close").onclick=()=>$("manual").close();
function showView(lab){
 engineering=lab;$("game").hidden=lab;$("engineering").hidden=!lab;
 $("engine").classList.toggle("selected",lab);$("player").classList.toggle("selected",!lab);
 if(f)render();
}
$("engine").onclick=()=>showView(true);$("player").onclick=()=>showView(false);
const isKey=()=>kind==="keyboard";
const key=(pad,keyboard)=>isKey()?keyboard:pad;
const num=n=>String(n).padStart(2,"0");
function makeDeck(){
 html("modes",modes.map(([title,tag,,,desc,color,d],i)=>`<div class="mode" id="m${i}"><em>${num(i)}</em><strong>${title}</strong><svg viewBox="0 0 100 28" preserveAspectRatio="none" aria-hidden="true"><path d="M1 23H99" stroke="#dce6e7" stroke-dasharray="3 3"/><path d="${d}" stroke="${color}" fill="none" stroke-width="2.2" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke"/></svg><small>${tag}</small></div>`).join(""));
}
let resetGeneration=null,resetNoticeUntil=0;
function clearTraces(){
 history=[];frozen=null;reference=null;
 txt("pause","冻结曲线");
}
function applyDemoReset(){
 // The simulator publishes the generation on every frame, including after
 // release. The browser can miss the exact reset tick without losing it.
 if(kind!=="pad"||!f.demo_reset)return;
 const generation=f.demo_reset.generation;
 if(resetGeneration!==null&&generation!==resetGeneration){
   resetRound();
   clearTraces();
   resetNoticeUntil=performance.now()+1500;
 }
 resetGeneration=generation;
}
function showResetNotice(connected){
 const notice=$("resetNotice");
 const held=f?.demo_reset?.held_ms||0;
 const pending=held>=300&&held<2000;
 const done=held>=2000||performance.now()<resetNoticeUntil;
 notice.hidden=kind!=="pad"||!connected||f?.phase==="Stop"||(!pending&&!done);
 if(notice.hidden)return;
 txt("resetNotice",pending?"再按住 View "+(Math.ceil((2000-held)/100)/10).toFixed(1)+" 秒复位 · 松开取消":
     held>=2000?"已复位 · 请松开 View":"已复位 · 00 标准模式");
}
const sse=new EventSource("/stream");
let startup="";
sse.addEventListener("startup",e=>{
 if(f&&deadline){remain=Math.max(0,deadline-performance.now());deadline=0;txt("start","继续计时")}
 startup=e.data;wasClosed=false;last=0;f=null;status();
});
sse.addEventListener("setup",e=>{
 startup="";wasClosed=false;
 kind=JSON.parse(e.data).kind;makeDeck();release();clearTraces();f=null;last=0;
 if(kind!=="pad")resetGeneration=null;
 resetNoticeUntil=0;
 txt("how",kind==="pad"?"短按 View 取消预选，长按 2 秒复位模拟夹爪、模式、计分、计时和曲线。":
    isKey()?"本页接受键盘模拟输入，不会连接机械臂。请使用英文输入法。":"当前通过 Xbox 操作，页面只显示数据。");
 txt("source",(kind==="live"?"实测":"模拟")+" · 相对起点 mm · 无场地限位");
 txt("speedlabel",kind==="live"?"实测水平速度 · 位姿差分":"模拟水平速度");
 txt("deckhint",key("十字键 ← → 选关  ·  ↑ ↓ 选档  ·  Menu 确认","← → 选关  ·  ↑ ↓ 选档  ·  Enter 确认  ·  退格取消")+
     (kind==="pad"?"  ·  长按 View 2 秒复位":""));
});
sse.onmessage=e=>{
 if(startup){clearTraces();startup=""}
 f=JSON.parse(e.data);last=performance.now();
 applyDemoReset();
 if(f.done){
   sse.close();mask=0;
   if(deadline){remain=Math.max(0,deadline-performance.now());deadline=0;txt("start","继续计时")}
 }
 history.push(f);
 if(history.length>3600)history.shift();
 render();
};
sse.onerror=()=>{last=0;release();wasClosed=true;status()};
function status(){
 const ended=f?.done;
 let ok=!ended&&performance.now()-last<900&&last>0;
 showResetNotice(ok);
 $("link").classList.toggle("off",!ok);
 txt("link",ended?"已结束":ok?names[kind]:(wasClosed?"连接断开":"等待数据"));
 const banner=$("banner");
 banner.hidden=ok&&f?.phase!=="Stop";
 if(!banner.hidden)txt("banner",ended?f.reason+" · 本次会话已结束，可在工程页导出记录。":ok?f.reason+" · 正在停止":wasClosed?"会话已断开，画面已冻结。请检查终端。":(!f&&startup)||"等待控制器数据 · 请连接手柄并松开全部输入");
 if(ok)wasClosed=false;
}
setInterval(status,400);
function info(){
 const {phase,preview:pr,mode,ready,braking,hold,pad}=f;
 if(phase==="Stop")return [f.done?"会话结束":"正在停止",f.reason,[]];
 if(braking&&f.grasp_unconfirmed)return ["未确认抓住物体","松开所有输入，检查夹爪。停稳后可长按 "+key("Y","L")+" 开爪重试。",[handRow,brake]];
 if(braking)return ["等待就绪","请松开所有输入，等待末端停稳和夹爪就绪。",[brake]];
 if(pr)return ["预选 · "+modes[pr.id][0],(pr.id?pr.assist?"辅助档 · ":"挑战档 · ":"对照档 · ")+"确认后生效，取消保留原模式。",[["切换模式","← →","← →"],["辅助 / 挑战","↑ ↓","↑ ↓"],["确认","Menu","Enter"],["取消","View","退格"]]];
 const keys=[move,liftRow,turn,handRow,fine,brake];
 if(phase==="Closing")return ["正在合爪","完成后松开全部输入，手动控制回升。",[brake]];
 if(phase==="Opening")return ["正在开爪","保持按住 "+key("Y","L")+" 直到完成，松开可中断。",[brake]];
 if(hold>0)return [pad.b?"准备合爪":"准备开爪","长按满半秒执行，提前松开取消。",[handRow,brake]];
 if(Math.abs(pad.ry)>.12)return [pad.ry<0?"手动上升":"手动下降","留意桌面和障碍，提前松杆减速。",[liftRow,fine,brake]];
 if(mode.id===2&&!f.requested.some(Boolean)&&(f.target.some(Boolean)||f.command[0]||f.command[1]))
   return ["弹簧回摆","留出往返空间。按 "+key("RB","空格")+" 结束回摆并减速，停稳后再操作夹爪。",keys];
 return [ready?"手动操作":"手动移动",ready?"停稳后长按合爪或开爪。抓取后自行控制升降。":modes[mode.id][4],keys];
}
const mm=n=>(n*1000).toFixed(1);
const speed=v=>Math.hypot(v[0],v[1])*1000;
function level(m){return !m.id?"对照":m.assist?"辅助":"挑战"}
function render(){
 status();if(!f)return;
 const [title,hint,keys]=info(),m=f.mode,id=m.id,sel=f.preview?.id;
 if(engineering){lab();return}
 txt("name",modes[id][0]+"模式");txt("modeid",num(id));txt("assist",level(m));txt("phase",title);txt("hint",hint);
 txt("grip",f.phase==="Closing"?"合爪中":f.phase==="Opening"?"开爪中":f.grasp_unconfirmed?"抓取未确认":"免标定");
 const sp=speed(f.measured);txt("spd",sp.toFixed(1));$("fill").style.width=Math.min(100,sp/30*100)+"%";
 $("progress").style.setProperty("--pct",Math.min(100,f.hold*200)+"%");
 txt("px",mm(f.pos[0]));txt("py",mm(f.pos[1]));txt("pz",mm(f.pos[2]));txt("theta",(f.angle*180/Math.PI).toFixed(0)+"°");
 html("keylist",keys.map(([text,p,k])=>'<div class="row"><span>'+text+'</span><kbd>'+key(p,k)+'</kbd></div>').join(""));
 for(let i=0;i<7;i++)$("m"+i).className="mode"+(i===id?" current":"")+(sel===i?" preview":"");
 txt("desc",modes[sel??id][4]);
 txt("baseReadout","基座 XYZ　"+f.base_mm.map(v=>v.toFixed(1)).join(" / ")+" mm　·　手动升降，无桌面限位。松杆可能有余动，按 "+key("RB","空格")+" 制动。");
 txt("attempts","完整开爪 "+f.deliveries+" 次 · 入箱人工计分");
 drawField("field",f,history,false);
}
function canvas(id){
 const el=$(id),w=el.clientWidth,h=el.clientHeight,d=Math.min(2,devicePixelRatio||1);
 if(el.width!==Math.round(w*d)||el.height!==Math.round(h*d)){el.width=Math.round(w*d);el.height=Math.round(h*d)}
 const c=el.getContext("2d");
 c.setTransform(d,0,0,d,0,0);c.clearRect(0,0,w,h);
 return [c,w,h]
}
function line(c,x,y,X,Y,color,width=1){
 c.beginPath();c.moveTo(x,y);c.lineTo(X,Y);c.strokeStyle=color;c.lineWidth=width;c.stroke();
}
function label(c,s,x,y,col,font="12px Consolas,monospace",align="center"){
 c.fillStyle=col;c.font=font;c.textAlign=align;c.fillText(s,x,y);
}
function circle(c,x,y,r,fill,stroke,width=1){
 c.beginPath();c.arc(x,y,r,0,Math.PI*2);
 if(fill){c.fillStyle=fill;c.fill()}
 if(stroke){c.strokeStyle=stroke;c.lineWidth=width;c.stroke()}
}
function drawField(id,F,arr,small){
 const [c,w,h]=canvas(id);
 const scale=Math.max(1,Math.ceil(Math.max(Math.abs(F.pos[0])*1100/100,Math.abs(F.pos[1])*1100/160)));
 const l=[-160*scale,160*scale],b=[-100*scale,100*scale];
 const m=small?20:32,r=Math.min((w-2*m-22)/(l[1]-l[0]),(h-2*m)/(b[1]-b[0]));
 if(r<=0)return;
 const X=y=>w/2+((l[1]+l[0])/2-y)*r,Y=x=>h/2+((b[1]+b[0])/2-x)*r;
 const left=X(l[1]),top=Y(b[1]),right=X(l[0]),bottom=Y(b[0]);
 const bg=c.createRadialGradient(w/2,h/2,5,w/2,h/2,w*.6);
 bg.addColorStop(0,"#174254");bg.addColorStop(1,"#0c2432");c.fillStyle=bg;c.fillRect(0,0,w,h);
 for(let n=1;n<120;n++)circle(c,(n*547.82)%w,(n*n*99.67)%h,n%6===0?1:.55,"#a8e2e838");
 const step=10**Math.floor(Math.log10(40/r))*(40/r/10**Math.floor(Math.log10(40/r))>=5?5:2);
 for(let k=Math.ceil(l[0]/step);k<=Math.floor(l[1]/step);k++){
   const x=X(k*step);line(c,x,top,x,bottom,k?"#81bdd02c":"#99d6db59");
   if(!small&&((k%2===0&&step*r>17)||k%4===0))label(c,+(k*step).toPrecision(3),x,bottom+17,"#8db6c0","11px Consolas")
 }
 for(let k=Math.ceil(b[0]/step);k<=Math.floor(b[1]/step);k++){
   const y=Y(k*step);line(c,left,y,right,y,k?"#81bdd02c":"#99d6db59");
   if(!small&&k%2===0)label(c,+(k*step).toPrecision(3),left-8,y+4,"#8db6c0","11px Consolas","right")
 }
 c.strokeStyle="#689dac80";c.strokeRect(left,top,right-left,bottom-top);
 for(const i of [-1,1])for(const j of [-1,1]){
   const x=i>0?left:right,y=j>0?top:bottom;
   line(c,x,y,x+10*i,y,"#9ac9d6",2);line(c,x,y,x,y+10*j,"#9ac9d6",2)
 }
 if(!small){label(c,"+Y  ←",left+1,top-10,"#b2d6da","bold 12px Consolas","left");label(c,"↑  +X",X(0),top-10,"#b2d6da","bold 12px Consolas")}
 circle(c,X(0),Y(0),3,"#b2d6da");
 const x=X(F.pos[1]*1000),y=Y(F.pos[0]*1000);
 c.beginPath();
 for(const prev of arr.slice(-400)){c.lineTo(X(prev.pos[1]*1000),Y(prev.pos[0]*1000))}
 c.strokeStyle="#60e3d3aa";c.lineWidth=2.2;c.stroke();
 if(!small){
   c.setLineDash([4,5]);line(c,x,top,x,bottom,"#6debd289");line(c,left,y,right,y,"#6debd289");c.setLineDash([]);
   if(F.mode.id===4&&F.mode.assist)circle(c,x-F.queued[1]*1000*r,y-F.queued[0]*1000*r,8,null,"#ffc77a",2);
 }
 c.save();c.translate(x,y);c.rotate(-F.angle);const s=small?.52:(w<450?.68:1);
 c.scale(s,s);circle(c,0,0,29,"#12484caa","#61e3c58c");
 c.shadowColor="#25e9c3";c.shadowBlur=14;
 circle(c,0,0,4.5,"#92ffe2");
 for(const sign of [-1,1]){
   c.save();c.scale(sign,1);const a=F.carrying?8:16;
   c.strokeStyle="#86fadc";c.lineWidth=4;c.lineJoin="round";c.beginPath();c.moveTo(a-4,-12);c.lineTo(a,-12);c.lineTo(a,12);c.lineTo(a-4,12);c.stroke();c.restore();
 }
 c.restore();
 if(!small){
   if(F.preview){c.fillStyle="#071924aa";c.fillRect(0,0,w,h);label(c,num(F.preview.id)+"    "+modes[F.preview.id][0]+"  /  "+level(F.preview),w/2,h/2,"#fbce88","bold 24px Microsoft YaHei");label(c,key("Menu 确认   ·   View 取消","Enter 确认   ·   退格取消"),w/2,h/2+32,"white","14px Microsoft YaHei")}
 }
}
const colors=["#72879b","#a579cf","#00987e","#d37324","#3346b5"];
function chart(arr,axis){
 const [c,w,h]=canvas("chart"),end=arr.at(-1).elapsed;
 const x=t=>46+(w-58)*(1+(t-end)/8),y=v=>18+(h-46)*(.5-v/80);
 for(let n=-40;n<=40;n+=20){
   line(c,46,y(n),w-12,y(n),n?"#dfe9ea":"#a8bfbe");
   label(c,n,38,y(n)+4,"#536f77","12px Consolas","right")
 }
 for(let n=0;n<=8;n+=2){const a=x(end-n);line(c,a,18,a,h-28,"#dfe9ea");label(c,n?"−"+n+"s":"0",a,h-7,"#536f77")}
 c.save();c.beginPath();c.rect(46,18,w-58,h-46);c.clip();
 function plot(data,fn,j){
   c.beginPath();const offset=end-data.at(-1).elapsed;
   for(const p of data){if(p.elapsed+offset>=end-8.1)c.lineTo(x(p.elapsed+offset),y(fn(p)))}
   c.setLineDash(j===0?[3,3]:j===4?[6,3]:[]);c.strokeStyle=colors[j];c.lineWidth=j===0?1.3:2;c.stroke()
 }
 plot(arr,p=>p.requested[axis]*30,0);
 plot(arr,p=>p.target[axis]*1000,1);
 plot(arr,p=>p.command[axis]*1000,2);
 plot(arr,p=>p.measured[axis]*1000,3);
 if(reference)plot(reference,p=>p.measured[axis]*1000,4);c.restore();
}
const dataRows=rows=>rows.map(([k,v])=>'<div class="row"><span>'+k+'</span><strong>'+v+'</strong></div>').join("");
function lab(){
 if(!f)return;
 const arr=frozen||history,F=arr.at(-1),axis=Number($("axis").value);
 if(!F)return;
 const mode=F.mode,M=modes[mode.id];
 txt("liveMode",num(mode.id)+"  "+M[0]+"  /  "+(frozen?"已冻结":names[kind]));
 txt("model",M[2]);txt("level",level(mode));txt("formula",M[3]);txt("math",M[4]);
 html("legend",["摇杆 × 30","目标","整形指令",kind==="live"?"实测估算":"模拟速度",...(reference?["对照速度"]:[])].map((s,i)=>'<span><i style="background:'+colors[i]+'"></i>'+s+'</span>').join(""));
 html("data",dataRows([["摇杆输入",(F.requested[axis]*100).toFixed(0)+" %"],["目标速度",mm(F.target[axis])+" mm/s"],["整形指令",mm(F.command[axis])+" mm/s"],["位姿差分",mm(F.measured[axis])+" mm/s"],["队列位移",mm(F.queued[axis])+" mm"]]));
 txt("compare",reference?"对照取自 "+modes[reference.at(-1).mode.id][0]+" · "+level(reference.at(-1).mode)+"，按窗口末端对齐。":"单位 mm/s。灰线为归一化输入 × 30，用于比较时间响应。");
 txt("baseLab","基座 XYZ　"+F.base_mm.map(v=>v.toFixed(1)).join(" / ")+" mm");
 txt("labhint",f.preview?"预选 "+num(f.preview.id)+" "+modes[f.preview.id][0]+" · "+level(f.preview)+"，按 "+key("Menu","Enter")+" 确认。":info().slice(0,2).join(" · "));
 txt("stats","瞄准 "+F.stats.seconds.toFixed(1)+" s · 反向 "+F.stats.reversals+" 次 · 制动 "+F.stats.brakes+" 次");
 html("labstate",dataRows([["当前阶段",{Aim:"手动",Closing:"合爪",Opening:"开爪",Stop:"停止"}[F.phase]],["X",mm(F.pos[0])+" mm"],["Y",mm(F.pos[1])+" mm"],["Z",mm(F.pos[2])+" mm"],["运行时间",F.elapsed.toFixed(1)+" s"]]));
 chart(arr,axis);drawField("path",F,arr,true);
}
$("capture").onclick=()=>{reference=(frozen||history).slice(-320);lab()};
$("clear").onclick=()=>{reference=null;lab()};
$("pause").onclick=()=>{frozen=frozen?null:history.slice();txt("pause",frozen?"继续显示":"冻结曲线");lab()};
$("axis").onchange=()=>{lab();$("axis").blur()};
$("csv").onclick=()=>{
 const rows=["t_s,mode,assist,phase,u_x,u_y,target_x_mm_s,target_y_mm_s,cmd_x_mm_s,cmd_y_mm_s,cmd_z_mm_s,meas_x_mm_s,meas_y_mm_s,meas_z_mm_s,x_mm,y_mm,z_mm,aim_s,reversals,brakes,carrying,open_cycles,lb,rb,a,b,y"];
 for(const a of frozen||history){
  const values=[...a.target,...a.command.slice(0,3),...a.measured,...a.pos].map(v=>(v*1000).toFixed(4));
  const buttons=[a.pad.lb,a.pad.rb,a.pad.a,a.pad.b,a.pad.y].map(Number);
  rows.push([a.elapsed,a.mode.id,Number(a.mode.assist),a.phase,...a.requested,...values,
     a.stats.seconds.toFixed(3),a.stats.reversals,a.stats.brakes,Number(a.carrying),a.deliveries,...buttons].join(","));
 }
 const a=document.createElement("a");a.href=URL.createObjectURL(new Blob([rows.join("\n")],{type:"text/csv"}));a.download="franka-"+kind+"-"+Date.now()+".csv";a.click();setTimeout(()=>URL.revokeObjectURL(a.href),1000);
};
let score=0,remain=60000,deadline=0;
$("plus").onclick=()=>txt("score",++score);
$("minus").onclick=()=>txt("score",score=Math.max(0,score-1));
$("start").onclick=()=>{
 if(deadline){remain=Math.max(0,deadline-performance.now());deadline=0;txt("start","继续计时")}
 else{if(!remain)remain=60000;deadline=performance.now()+remain;txt("start","暂停计时")}
};
function resetRound(){
 deadline=0;remain=60000;score=0;
 txt("score",0);txt("clock","01:00");txt("start","开始计时");
}
$("reset").onclick=resetRound;
setInterval(()=>{
 if(deadline){remain=Math.max(0,deadline-performance.now());if(!remain){deadline=0;txt("start","再来一轮")}}
 const seconds=Math.ceil(remain/1000);txt("clock",num(Math.floor(seconds/60))+":"+num(seconds%60))
},150);
