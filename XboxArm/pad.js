// macOS only. Emit a complete sample even when all inputs stay unchanged.
ObjC.import('GameController')
$.GCController.setShouldMonitorBackgroundEvents(true)
const out=$.NSFileHandle.fileHandleWithStandardOutput
let pad=null,g,keys
while(true){
 $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(.02))
 const list=$.GCController.controllers
 let c=null
 for(let i=0;i<Number(list.count);i++){
  let d=list.objectAtIndex(i)
  if(/xbox/i.test(d.vendorName.js)){c=d;break}
 }
 if(!c && !pad)continue
 if(!c || (pad && !pad.isEqual(c))){
  out.writeData($('{"connected":false}\n').dataUsingEncoding($.NSUTF8StringEncoding))
  break
 }
 if(!pad){
  pad=c;g=c.extendedGamepad
  keys=[g.leftShoulder,g.rightShoulder,g.buttonA,g.buttonB,g.buttonX]
 }
 let l=g.leftThumbstick,r=g.rightThumbstick
 let [lb,rb,a,b,x]=keys.map(k=>!!k.isPressed)
 let data={lx:l.xAxis.value,ly:l.yAxis.value,rx:r.xAxis.value,ry:r.yAxis.value,lb,rb,a,b,x}
 out.writeData($(JSON.stringify(data)+'\n').dataUsingEncoding($.NSUTF8StringEncoding))
 if(x)break
}
