"use strict";
const $=id=>document.getElementById(id);
const txt=(id,value)=>{if($(id).textContent!==String(value))$(id).textContent=value};
const html=(id,value)=>{if($(id)._last!==value){$(id).innerHTML=value;$(id)._last=value}};
const modes=[
 ["标准","直接跟随","比例映射","v = K u","左摇杆直接给出目标速度，作为五种挑战模式的对照。","#008977","M1 23H23V5H79V23H99"],
 ["冰面","提前收杆","分段一阶惯性","T dv/dt + v = K u","推杆时 T = 0.5 s，松杆后 T = 1.1 s。提前收杆，留出滑行距离。","#3175ba","M1 23H11C18 1 40 4 52 4C58 22 76 23 99 23"],
 ["弹簧","随速回摆","变阻尼弹簧","x″ + 2ζΩx′ + Ω²x = 0","松杆时移动越快，回摆越大，衰减较慢。想停得准，先慢慢收杆。","#9260bd","M1 24C11 24 13 -6 25 5S37 23 47 15 58 8 68 12 78 13 99 12"],
 ["太空","反推减速","双积分","dv/dt = K u","满推加速度 12 mm/s²。松杆漂移 1.5 s 后减速，持续反推会取消计时。","#d88029","M1 23H13L38 5H80L97 23"],
 ["延迟","信号断续","随机延迟与丢包","v = K u(t − τ) · 丢包时目标为零","水平输入随机延迟 120–300 ms，偶尔会丢失一段。松杆后仍可能有余动。","#bb5478","M1 23H30V5H49V23H67V5H87V23H99"],
 ["泥沼","用力脱困","静摩擦与滑动摩擦","脱困后 v = K (r − 0.25) / 0.75","推到 60% 并保持，越用力越快脱困。脱困后轻推可走，收到 25% 或反推会重新陷住。","#99602b","M1 23H30V6H52L80 19V23H99"]
];
const names={live:"实机 · Xbox",keyboard:"离线 · 键盘",pad:"离线 · Xbox"};
let kind="",f,last=0,history=[],frozen=null,reference=null,engineering=false,wasClosed=false;
const liftRow=["上升 / 下降","RS ↑ ↓","R / F"], handRow=["长按合爪 / 开爪","B / Y","K / L"];
const fine=["按住微调","LB","Shift"],brake=["制动","RB","空格"],move=["水平移动","LS","WASD"],turn=["调整朝向","LT / RT","U / O"];
const homeRow=["长按 0.5 秒回原点","A","H"],cancelHome=["取消回程","RB","空格"];
const exitRow=["停止并退出","X","X"];
const homeLabels={Raising:"正在上升",Horizontal:"正在水平返回",Lowering:"正在下降",Arrived:"已回到原点",Cancelled:"回程已取消"};
const rows=[move,liftRow,turn,handRow,homeRow,fine,["制动 / 取消回程","RB","空格"],["选模式","十字键左右","← / →"],["确认 / 取消","Menu / View","Enter / 退格"],exitRow];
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
function traceControls(){
 for(const id of ["capture","pause","csv"])$(id).disabled=!history.length;
 $("clear").disabled=!reference?.length;
}
traceControls();
function clearTraces(){
 history=[];frozen=null;reference=null;
 txt("pause","冻结曲线");
 traceControls();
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
 kind=JSON.parse(e.data).kind;makeDeck();clearKeys();clearTraces();f=null;last=0;
 if(kind!=="pad")resetGeneration=null;
 resetNoticeUntil=0;
 txt("how",kind==="pad"?"短按 View 取消预选，长按 2 秒复位模拟夹爪、模式、计分、计时和曲线。":
    isKey()?"本页接受键盘模拟输入，不会连接机械臂。请使用英文输入法。":"当前通过 Xbox 操作，页面只显示数据。");
 txt("source",(kind==="live"?"实测":"模拟")+" · 相对起点 mm · 无场地限位");
 txt("homeKey","长按 "+key("A","H")+" 回原点");
 txt("deckhint",key("十字键 ← → 选关  ·  Menu 确认","← → 选关  ·  Enter 确认  ·  退格取消")+
     (kind==="pad"?"  ·  长按 View 2 秒复位":""));
});
sse.onmessage=e=>{
 if(startup){clearTraces();startup=""}
 f=JSON.parse(e.data);last=performance.now();
 applyDemoReset();
 if(f.done){
   sse.close();clearKeys();
   if(deadline){remain=Math.max(0,deadline-performance.now());deadline=0;txt("start","继续计时")}
 }
 history.push(f);
 if(history.length===1)traceControls();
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
function mudStatus(frame){
 const depth=Math.min(100,Math.floor(Math.hypot(frame.pad.lx,frame.pad.ly)*100));
 if(frame.mud_progress===1)return ["已脱困",key("保持在 25% 以上可持续移动。反推或回中后需要重新脱困。","按住 Shift 可慢行，松开方向键后需要重新脱困。")];
 if(frame.mud_progress>0)return ["正在脱困 · "+Math.floor(frame.mud_progress*100)+"%","保持方向，进度满后开始移动。提前松开会取消。"];
 return ["陷入泥沼 · "+depth+"%","左摇杆推到 60% 并保持，满推约 0.22 秒脱困。"];
}
function info(){
 const {phase,preview:pr,mode,ready,braking,hold,pad}=f;
 if(phase==="Stop")return [f.done?"会话结束":"正在停止",f.reason,[]];
 if(phase==="Homing")return [homeLabels[f.home_stage]||"自动回原点","距原点 "+mm(Math.hypot(...f.pos))+" mm。回程保持当前朝向和夹爪开合。",[cancelHome,exitRow]];
 if(f.home_stage==="Arrived"||f.home_stage==="Cancelled")
   return [homeLabels[f.home_stage],braking?"松开全部输入，等待停稳。":"已恢复当前模式，可继续手动操作。",[move,homeRow,brake]];
 if(braking&&f.grasp_unconfirmed)return ["未确认抓住物体","松开所有输入，检查夹爪。停稳后可长按 "+key("Y","L")+" 开爪重试。",[handRow,brake]];
 if(braking)return ["等待就绪","请松开所有输入，等待末端停稳和夹爪就绪。",[brake]];
 if(pr)return ["预选 · "+modes[pr.id][0],level(pr)+"档 · "+"确认后生效，取消保留原模式。",[["切换模式","← →","← →"],["确认","Menu","Enter"],["取消","View","退格"]]];
 const keys=[move,liftRow,turn,handRow,homeRow,fine,brake];
 if(phase==="Closing")return ["正在合爪","完成后松开全部输入，手动控制回升。",[brake]];
 if(phase==="Opening")return ["正在开爪","保持按住 "+key("Y","L")+" 直到完成，松开可中断。",[brake]];
 if(hold>0)return [pad.a?"准备回原点":pad.b?"准备合爪":"准备开爪","长按满半秒执行，提前松开取消。",[pad.a?homeRow:handRow,brake]];
 if(Math.abs(pad.ry)>.12)return [pad.ry<0?"手动上升":"手动下降","留意桌面和障碍，提前松杆减速。",[liftRow,fine,brake]];
  if(mode.id===4&&f.simulated_loss)
    return ["模拟丢包","水平输入已丢弃。若仍推杆，信号恢复后会重新延迟起动。按 "+key("RB","空格")+" 制动。",keys];
  if(mode.id===4&&f.delay_ms)
    return ["模拟延迟 "+f.delay_ms+" ms","松杆后仍有排队动作。按 "+key("RB","空格")+" 清空队列并减速。",keys];
 if(mode.id===5&&f.requested.some(Boolean))return [...mudStatus(f),keys];
 if(mode.id===2&&!f.requested.some(Boolean)&&(f.target.some(Boolean)||f.command[0]||f.command[1]))
   return ["弹簧回摆","留出往返空间。按 "+key("RB","空格")+" 结束回摆并减速，停稳后再操作夹爪。",keys];
 return [ready?"手动操作":"手动移动",ready?"停稳后长按合爪或开爪。抓取后自行控制升降。":modes[mode.id][4],keys];
}
const mm=n=>(n*1000).toFixed(1);
const speed=v=>Math.hypot(v[0],v[1])*1000;
function level(m){return m.id?"挑战":"对照"}
function render(){
 status();if(!f)return;
 const [title,hint,keys]=info(),m=f.mode,id=m.id,sel=f.preview?.id;
 if(engineering){lab();return}
 txt("name",modes[id][0]+"模式");txt("modeid",num(id));txt("modeLevel",level(m));txt("phase",title);txt("hint",hint);
 const homing=f.phase==="Homing",stopping=f.phase==="Stop";
 txt("grip",f.phase==="Closing"?"合爪中":f.phase==="Opening"?"开爪中":f.grasp_unconfirmed?"抓取未确认":f.carrying?"夹持中":homing?"自动回原点":"免标定");
 txt("homeXY",mm(Math.hypot(f.pos[0],f.pos[1]))+" mm");
 txt("homeZ",mm(f.pos[2])+" mm");
 txt("homeKey",stopping?title:homing?key("RB","空格")+" 取消回程":"长按 "+key("A","H")+" 回原点");
 const vertical=f.home_stage==="Raising"||f.home_stage==="Lowering"||f.command[2]!==0;
 const vmax=vertical?f.vertical_limit_mm_s:f.horizontal_limit_mm_s;
 txt("speedlabel",(kind==="live"?"实测":"模拟")+(vertical?"升降":"水平")+"速度 · 限速 "+vmax);
 const sp=vertical?Math.abs(f.measured[2])*1000:speed(f.measured);
 txt("spd",sp.toFixed(1));$("fill").style.width=Math.min(100,sp/vmax*100)+"%";
 const progress=id===5&&f.mud_progress>0?f.mud_progress:f.hold*2;
 $("progress").style.setProperty("--pct",Math.min(100,progress*100)+"%");
 txt("px",mm(f.pos[0]));txt("py",mm(f.pos[1]));txt("pz",mm(f.pos[2]));txt("theta",(f.angle*180/Math.PI).toFixed(0)+"°");
 html("keylist",keys.map(([text,p,k])=>'<div class="row"><span>'+text+'</span><kbd>'+key(p,k)+'</kbd></div>').join(""));
 for(let i=0;i<modes.length;i++)$("m"+i).className="mode"+(i===id?" current":"")+(sel===i?" preview":"");
 txt("desc",homing?"回程中暂停当前手感，结束后恢复"+modes[id][0]+"模式。":modes[sel??id][4]);
 const note=homing?"在起点和原点中较高的高度平移，按 "+key("RB","空格")+" 取消回程。":"手动升降，无桌面限位。松杆可能有余动，按 "+key("RB","空格")+" 制动。";
 txt("baseReadout","基座 XYZ　"+f.base_mm.map(v=>v.toFixed(1)).join(" / ")+" mm"+(stopping?"":"　·　"+note));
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
 const x=X(F.pos[1]*1000),y=Y(F.pos[0]*1000);
 c.beginPath();
 for(const prev of arr.slice(-400)){c.lineTo(X(prev.pos[1]*1000),Y(prev.pos[0]*1000))}
 c.strokeStyle="#60e3d3aa";c.lineWidth=2.2;c.stroke();
 if(!small){
   c.setLineDash([4,5]);line(c,x,top,x,bottom,"#6debd289");line(c,left,y,right,y,"#6debd289");c.setLineDash([]);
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
 // Draw above the trajectory, including when the claw is right at home.
 c.save();c.translate(X(0),Y(0));c.rotate(Math.PI/4);
 const hsize=small?4:6;
 c.strokeStyle="#f3c675";c.lineWidth=2;c.strokeRect(-hsize,-hsize,hsize*2,hsize*2);
 c.restore();
 if(!small)label(c,"原点",X(0)+(x>X(0)?-1:1)*31,Y(0)-18,"#f3c675","600 12px Microsoft YaHei");
 if(!small){
   if(F.preview){c.fillStyle="#071924aa";c.fillRect(0,0,w,h);label(c,num(F.preview.id)+"    "+modes[F.preview.id][0]+"  /  "+level(F.preview),w/2,h/2,"#fbce88","bold 24px Microsoft YaHei");label(c,key("Menu 确认   ·   View 取消","Enter 确认   ·   退格取消"),w/2,h/2+32,"white","14px Microsoft YaHei")}
 }
}
const colors=["#72879b","#a579cf","#00987e","#d37324","#3346b5"];
function chart(arr,axis){
 const [c,w,h]=canvas("chart"),end=arr.at(-1).elapsed;
 const max=arr.at(-1).horizontal_limit_mm_s;
 const x=t=>46+(w-58)*(1+(t-end)/8),y=v=>18+(h-46)*(.5-v/(2.2*max));
 for(let i=-2;i<=2;i++){
   const n=i*max/2;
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
 plot(arr,p=>p.requested[axis]*p.horizontal_limit_mm_s,0);
 plot(arr,p=>p.target[axis]*1000,1);
 plot(arr,p=>p.command[axis]*1000,2);
 plot(arr,p=>p.measured[axis]*1000,3);
 if(reference?.length)plot(reference,p=>p.measured[axis]*1000,4);c.restore();
}
const dataRows=rows=>rows.map(([k,v])=>'<div class="row"><span>'+k+'</span><strong>'+v+'</strong></div>').join("");
function lab(){
 if(!f)return;
 const arr=frozen||history,F=arr.at(-1),axis=Number($("axis").value);
 if(!F)return;
 const mode=F.mode,M=modes[mode.id];
 txt("liveMode",num(mode.id)+"  "+M[0]+"  /  "+(frozen?"已冻结":names[kind]));
 if(F.phase==="Homing"){
   txt("model","分段回原点");txt("level",homeLabels[F.home_stage]);txt("formula","v = −K Δp");
   txt("math","按当前段的位置偏差计算目标速度。回程暂时停用挑战手感，到位后恢复原档。");
 }else{
   txt("model",M[2]);txt("level",level(mode));txt("formula",M[3]);txt("math",M[4]);
   if(mode.id===4)txt("math",F.simulated_loss?"模拟丢包 · 水平队列已清空":F.delay_ms?"本段模拟延迟 "+F.delay_ms+" ms":M[4]);
   if(mode.id===5&&F.requested.some(Boolean)&&!F.braking&&!F.preview&&Math.abs(F.pad.ry)<=.12)txt("math",mudStatus(F).join(" · "));
 }
 html("legend",["摇杆 × "+F.horizontal_limit_mm_s,"目标","整形指令",kind==="live"?"实测估算":"模拟速度",...(reference?["对照速度"]:[])].map((s,i)=>'<span><i style="background:'+colors[i]+'"></i>'+s+'</span>').join(""));
 html("data",dataRows([["摇杆输入",(F.requested[axis]*100).toFixed(0)+" %"],["目标速度",mm(F.target[axis])+" mm/s"],["整形指令",mm(F.command[axis])+" mm/s"],["位姿差分",mm(F.measured[axis])+" mm/s"],["队列位移",mm(F.queued[axis])+" mm"]]));
 txt("compare",reference?.length?"对照取自 "+modes[reference.at(-1).mode.id][0]+" · "+level(reference.at(-1).mode)+"，按窗口末端对齐。":"单位 mm/s。灰线为归一化输入 × 各模式水平速度上限，用于比较时间响应。");
 txt("baseLab","基座 XYZ　"+F.base_mm.map(v=>v.toFixed(1)).join(" / ")+" mm");
 txt("labhint",f.preview?"预选 "+num(f.preview.id)+" "+modes[f.preview.id][0]+" · "+level(f.preview)+"，按 "+key("Menu","Enter")+" 确认。":info().slice(0,2).join(" · "));
 txt("stats","瞄准 "+F.stats.seconds.toFixed(1)+" s · 反向 "+F.stats.reversals+" 次 · 制动 "+F.stats.brakes+" 次");
 const stage=homeLabels[F.home_stage]||{Aim:"手动",Homing:"回原点",Closing:"合爪",Opening:"开爪",Stop:"停止"}[F.phase];
 html("labstate",dataRows([["当前阶段",stage],["距原点",mm(Math.hypot(...F.pos))+" mm"],["X",mm(F.pos[0])+" mm"],["Y",mm(F.pos[1])+" mm"],["Z",mm(F.pos[2])+" mm"],["运行时间",F.elapsed.toFixed(1)+" s"]]));
 chart(arr,axis);drawField("path",F,arr,true);
}
$("capture").onclick=()=>{if(!history.length)return;reference=(frozen||history).slice(-320);traceControls();lab()};
$("clear").onclick=()=>{reference=null;traceControls();lab()};
$("pause").onclick=()=>{if(!history.length)return;frozen=frozen?null:history.slice();txt("pause",frozen?"继续显示":"冻结曲线");lab()};
$("axis").onchange=()=>{lab();$("axis").blur()};
$("csv").onclick=()=>{
 if(!history.length)return;
 const rows=["t_s,mode,horizontal_limit_mm_s,phase,u_x,u_y,target_x_mm_s,target_y_mm_s,cmd_x_mm_s,cmd_y_mm_s,cmd_z_mm_s,meas_x_mm_s,meas_y_mm_s,meas_z_mm_s,x_mm,y_mm,z_mm,aim_s,reversals,brakes,carrying,open_cycles,lb,rb,a,b,y,delay_ms,simulated_loss,home_stage,home_distance_mm"];
 for(const a of frozen||history){
  const values=[...a.target,...a.command.slice(0,3),...a.measured,...a.pos].map(v=>(v*1000).toFixed(4));
  const buttons=[a.pad.lb,a.pad.rb,a.pad.a,a.pad.b,a.pad.y].map(Number);
  rows.push([a.elapsed,a.mode.id,a.horizontal_limit_mm_s,a.phase,...a.requested,...values,
     a.stats.seconds.toFixed(3),a.stats.reversals,a.stats.brakes,Number(a.carrying),a.deliveries,...buttons,a.delay_ms,Number(a.simulated_loss),
     a.home_stage,(Math.hypot(...a.pos)*1000).toFixed(4)].join(","));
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
