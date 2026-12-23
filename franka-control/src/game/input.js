"use strict";
// Keyboard simulation only. The live service has no input endpoint.
const letter=["KeyW","KeyS","KeyA","KeyD","KeyF","KeyK","KeyL","KeyX","KeyU","KeyO","ShiftLeft","Space","ArrowLeft","ArrowRight","ArrowUp","ArrowDown","Enter","Backspace","KeyR"];
let mask=0,sendChain=Promise.resolve();
function pushKeys(){
 if(!isKey())return;
 const bits=mask;
 sendChain=sendChain.then(()=>fetch("/keys/"+bits,{method:"POST",signal:AbortSignal.timeout(400)})).catch(()=>{});
}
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
