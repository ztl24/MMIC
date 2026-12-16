#!/bin/zsh
exec /usr/bin/osascript -l JavaScript <<'JXA'
ObjC.import('Cocoa')
ObjC.import('WebKit')
ObjC.import('GameController')
$.GCController.setShouldMonitorBackgroundEvents(true)
const app=$.NSApplication.sharedApplication
app.setActivationPolicy(0)
const rect=$.NSMakeRect(0,0,920,700)
const win=$.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer(rect,15,2,false)
win.releasedWhenClosed=false
win.title='Xbox  ·  手柄监视器'
win.contentMinSize=$.NSMakeSize(590,470)
const web=$.WKWebView.alloc.initWithFrameConfiguration(rect,$.WKWebViewConfiguration.new)
win.contentView=web
win.center
win.makeKeyAndOrderFront(null)
app.activateIgnoringOtherApps(true)
const html=`
<!doctype html><meta charset=utf-8><title>loading</title>
<style>
*{box-sizing:border-box}body{background:radial-gradient(ellipse at 50% 47%,#233333,#101618 68%);color:#f1f6f5;font:500 clamp(13px,2.25vmin,20px) -apple-system,sans-serif;margin:0;height:100vh;display:grid;grid-template-rows:auto auto minmax(0,1fr) auto auto;padding:3.6vh 6vw;gap:2.2vh;user-select:none}
header,.row,.pair,footer{display:flex;align-items:center;justify-content:space-between}
header{padding-bottom:2.3vh;border-bottom:1px solid #ffffff19}strong{font-size:1.32em}small{color:#9faeb0;font-size:.86em}#status{color:#ffc86d;font-size:.88em}#status.live,b{color:#68efbe}
.pair{gap:8vw}.pair>div{flex:1}b{font-variant-numeric:tabular-nums}i{display:block;height:1.2vh;background:#364145;border-radius:8px;overflow:hidden;margin-top:1.2vh}em{display:block;height:100%;background:#68efbe;width:0}
svg{width:100%;height:100%;overflow:visible}text{fill:#eee;text-anchor:middle;dominant-baseline:central;font:bold 16px -apple-system}
.key{fill:url(#key);stroke:#070b0e;stroke-width:2}.active .key,.active.key{fill:#68efbe;stroke:#baffea;filter:drop-shadow(0 0 6px #53ffd799)}.active text{fill:#13201b!important}
footer{border-top:1px solid #ffffff19;padding-top:2vh;gap:14px}#held{flex:1;text-align:right;font-size:.94em}#held:empty:after{content:'—';color:#879695}
</style>
<header><strong>Xbox　<small>手柄监视器</small></strong><span id=status>●　等待连接</span></header>
<div class=pair id=triggers></div>
<svg viewBox="0 0 740 430">
<defs>
<linearGradient id=shell x2=".2" y2="1"><stop stop-color="#626c74"/><stop offset=".18" stop-color="#414a53"/><stop offset=".8" stop-color="#242a32"/><stop offset="1" stop-color="#151a20"/></linearGradient>
<linearGradient id=key x2="0" y2="1"><stop stop-color="#414950"/><stop offset="1" stop-color="#11161b"/></linearGradient>
<radialGradient id=cap><stop stop-color="#252b32"/><stop offset=".77" stop-color="#191f24"/><stop offset=".93" stop-color="#444b51"/><stop offset="1" stop-color="#14181f"/></radialGradient>
</defs>
<g id=shoulders></g>
<path d="M160 57 Q199 34 265 55 Q370 70 475 55 Q541 34 580 57 C645 76 701 255 704 349 C707 422 656 443 612 393 L537 304 Q519 286 489 286 H251 Q221 286 203 304 L128 393 C84 443 33 422 36 349 C39 255 95 76 160 57Z" fill="url(#shell)" stroke="#778287" stroke-width="1.5" style="filter:drop-shadow(0 13px 13px #0006)"/>
<g id=controls></g>
</svg>
<div class=pair id=sticks></div>
<footer><small>当前输入</small><span id=held></span></footer>
<script>
const el=id=>document.getElementById(id)
const add=(id,s)=>el(id).insertAdjacentHTML('beforeend',s)
for(let j=0;j<2;j++){
 let side=j?'R':'L'
 add('triggers','<div><div class=row>'+side+'T　'+(j?'右':'左')+'扳机<b id=t'+j+'>0%</b></div><i><em id=bar'+j+'></em></i></div>')
 add('sticks','<div class=row>'+side+'S　'+(j?'右':'左')+'摇杆<b id=s'+j+'>回中</b></div>')
 let x=j?555:185
 add('shoulders','<g id=k'+(j+4)+' transform="translate('+x+' 39) rotate('+(j?10:-10)+')"><rect class="key" x="-68" y="-22" width="136" height="52" rx="20"/><text y="-6">'+side+'B</text></g>')
 let pos=j?'456 225':'187 148'
 add('controls','<g transform="translate('+pos+')"><circle r="58" fill="#14191f" stroke="#56616a" stroke-width="3"/><circle r="51" fill="#080c11"/><line id=line'+j+' stroke="#68efbe" stroke-width="5" stroke-linecap="round"/><g id="move'+j+'"><circle r="34" fill="url(#cap)" stroke="#111"/><circle id=k'+(j+6)+' class="key" r="24" style="fill-opacity:.35"/><text>'+side+'S</text></g></g>')
}
function key(n,x,y,r,label,color,size){
 add('controls','<g id=k'+n+' transform="translate('+x+' '+y+')"><circle class="key" r="'+r+'"/><text style="fill:'+color+';font-size:'+size+'px">'+label+'</text></g>')
}
;['A','B','X','Y'].forEach((k,i)=>key(i,[552,601,503,552][i],[193,144,144,95][i],23,k,['#83eb80','#ff746d','#63baff','#ffdc61'][i],24))
key(8,424,145,16,'☰','white',15)
key(9,316,145,16,'⧉','white',18)
key(10,370,99,24,'Xbox','white',15)
key(11,370,183,15,'⇧','white',18)
add('controls','<circle cx="284" cy="225" r="54" fill="#161a20" stroke="#515960" stroke-width="3"/>')
for(let j=0;j<4;j++)add('controls','<g id=k'+(12+j)+' transform="translate(284 225) rotate('+(90*j)+')"><path class="key" d="M0 0L-16 -16V-42Q0 -49 16 -42V-16Z"/><text y="-30" style="font-size:11px">▲</text></g>')
const names=['A','B','X','Y','LB','RB','LS','RS','菜单','视图','Xbox','分享','↑','→','↓','←']
let last=[],timeouts=[]
function render(data){
 const online=!!data,held=[]
 el('status').className=online?'live':''
 el('status').textContent=online?'●　Xbox Wireless Controller 已连接':'●　等待 Xbox 手柄连接'
 let [keys,values]=data||[[],[0,0,0,0,0,0]]
 names.forEach((name,i)=>{
  const down=!!keys[i],node=el('k'+i)
  if(down)held.push(name)
  if(last[i]!==down||!online){
   clearTimeout(timeouts[i])
   if(!down&&online)timeouts[i]=setTimeout(()=>node.classList.remove('active'),85)
   else node.classList.toggle('active',down)
   last[i]=down
  }
 })
 for(let j=0;j<2;j++){
  let v=Math.round(values[4+j]*100),side=j?'R':'L'
  el('t'+j).textContent=el('bar'+j).style.width=v+'%'
  if(v)held.push(side+'T '+v+'%')
  let x=values[2*j],y=values[2*j+1],r=Math.hypot(x,y)
  if(r<.12)x=y=r=0
  let dir=['右 →','右上 ↗','上 ↑','左上 ↖','左 ←','左下 ↙','下 ↓','右下 ↘'][(Math.round(Math.atan2(y,x)*4/Math.PI)+8)%8]
  el('s'+j).textContent=r?dir+'　'+Math.min(100,Math.round(r*100))+'%':'回中'
  if(r)held.push(side+'S '+dir)
  let m=el('move'+j),line=el('line'+j)
  m.setAttribute('transform','translate('+x*21+' '+(-y*21)+')')
  line.setAttribute('x2',r?x/r*55:0);line.setAttribute('y2',r?-y/r*55:0)
  line.style.opacity=r?1:0
  m.firstChild.setAttribute('stroke',r||keys[j+6]?'#68efbe':'#101418')
  m.firstChild.setAttribute('stroke-width',3)
 }
 el('held').textContent=held.join('  +  ')||(online?'空闲':'')
}
render(null)
document.title='ready'
</script>
`
ObjC.import('stdlib')
web.loadHTMLStringBaseURL(html,$.NSURL.URLWithString('about:blank'))
const names=['Button A','Button B','Button X','Button Y','Left Shoulder','Right Shoulder','Left Thumbstick Button','Right Thumbstick Button','Button Menu','Button Options','Button Home','Button Share','Direction Pad Up','Direction Pad Right','Direction Pad Down','Direction Pad Left']
let pad=null,buttons=[],sticks=[],g,next=0,last='',ready=false,busy=false
const done=(a,b)=>{busy=false;if(b && !b.isNil())console.log(b.description.js)}
function update(){
 if(!win.isVisible && !win.isMiniaturized)$.exit(0)
 if(!ready){if(web.title.js!=='ready')return;ready=true}
 if(Date.now()>next){
  next=Date.now()+450
  const list=$.GCController.controllers
  let c=null
  for(let i=0;i<Number(list.count);i++){
   let candidate=list.objectAtIndex(i)
   if(/xbox/i.test(candidate.vendorName.js)){c=candidate;break}
  }
  if(!c)pad=null
  else if(!pad||!pad.isEqual(c)){
   pad=c;g=c.extendedGamepad
   let dict=c.physicalInputProfile.buttons,keys=ObjC.deepUnwrap(dict.allKeys)
   buttons=names.map(n=>keys.includes(n)?dict.objectForKey(n):null)
   sticks=[g.leftThumbstick,g.rightThumbstick]
  }
 }
 if(busy)return
 const data=pad?[buttons.map(b=>b&&b.isPressed?1:0),[sticks[0].xAxis.value,sticks[0].yAxis.value,sticks[1].xAxis.value,sticks[1].yAxis.value,g.leftTrigger.value,g.rightTrigger.value]]:null
 const state=JSON.stringify(data)
 if(last!==state){
  last=state;busy=true
  web.evaluateJavaScriptCompletionHandler('render('+state+')',done)
 }
}
const timer=$.NSTimer.scheduledTimerWithTimeIntervalRepeatsBlock(1/60,true,()=>{
 try{update()}catch(e){console.log(String(e));$.exit(1)}
})
app.run
JXA
