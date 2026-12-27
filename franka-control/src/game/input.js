"use strict";
// Keyboard simulation only. The live service has no input endpoint.
const letter=["KeyW","KeyS","KeyA","KeyD","KeyF","KeyK","KeyL","KeyX","KeyU","KeyO","ShiftLeft","Space","ArrowLeft","ArrowRight",null,null,"Enter","Backspace","KeyR","KeyH"];
let mask=0,sending=false,pending=null;
// Keep only the newest state behind the in-flight POST. A key release
// supersedes held-key refreshes even if the server is slow.
async function pushKeys(){
 if(!isKey())return;
 pending=mask;
 if(sending)return;
 sending=true;
 try{
  while(pending!==null){
   const bits=pending;
   pending=null;
   try{await fetch("/keys/"+bits,{method:"POST",signal:AbortSignal.timeout(400)})}
   catch{/* The next held-key refresh or release carries the full state. */}
  }
 }finally{sending=false}
}
function clearKeys(){mask=0;pending=null}
function release(){if(mask){mask=0;pushKeys()}}
window.addEventListener("blur",release);
document.addEventListener("visibilitychange",release);
document.getElementById("manual")?.addEventListener("close",release);
document.getElementById("help")?.addEventListener("click",release);
document.getElementById("axis")?.addEventListener("focus",release);
for(const name of ["keydown","keyup"]) document.addEventListener(name,e=>{
 if(!isKey()||f?.done||f?.phase==="Stop")return;
 if(name==="keydown"&&(e.ctrlKey||e.metaKey||e.altKey||document.getElementById("manual")?.open||e.target.tagName==="SELECT"))return;
 let i=letter.indexOf(e.code);if(e.code==="ShiftRight")i=10;
 if(i<0)return;
 e.preventDefault();if(e.repeat)return;
 const bit=1<<i;
 mask=name==="keydown"?mask|bit:mask&~bit;
 pushKeys();
});
setInterval(()=>{if(mask)pushKeys()},160);
