"""Pure mapping. No hardware, network or robot SDK calls."""
from dataclasses import dataclass
from math import hypot, isfinite, dist
from collections import deque

Vec = tuple[float, float, float]
ZERO = (0., 0., 0.)

@dataclass(frozen=True)
class Pad:
    lx: float = 0
    ly: float = 0
    rx: float = 0
    ry: float = 0
    lb: bool = False
    rb: bool = False
    a: bool = False
    b: bool = False
    x: bool = False
    connected: bool = True

@dataclass(frozen=True)
class Feedback:
    # Sample timestamp in the same monotonic clock as step(now).
    stamp: float
    position: Vec                 # task frame, metres
    forward: Vec                  # TCP forward unit vector in task frame
    gap_mm: float                 # measured jaw opening

@dataclass(frozen=True)
class Intent:
    phase: str
    task_xyz: Vec = ZERO          # normalized manual translation
    tool_xyz: Vec = ZERO          # normalized manual rotation
    direction: Vec = ZERO         # auto, task frame
    target: Vec | None = None     # hard endpoint for RETURN
    grip: str = 'KEEP'
    reason: str = ''

@dataclass(frozen=True)
class Config:
    deadzone: float = .12
    stable_s: float = .4
    spread_mm: float = .2
    min_samples: int = 6
    tolerance_m: float = .0001
    max_gap_s: float = .15
    advance_s: float = 10.
    closing_s: float = 5.
    return_s: float = 12.

def stick(x, y, deadzone):
    r = hypot(x, y)
    if r <= deadzone:
        return 0., 0.
    gain = (min(1., r) - deadzone) / (1. - deadzone) / r
    return x * gain, y * gain

class Mapper:
    def __init__(self, config=Config()):
        self.c = config
        self.phase = 'MANUAL'
        self.previous = Pad()
        self.last = self.stamp = None
        self.samples = deque()
        self.reason = ''
        self.armed = False

    def stop(self, reason):
        self.phase, self.reason = 'STOP', reason
        return Intent('STOP', grip='HALT', reason=reason)

    def step(self, now: float, p: Pad, f: Feedback) -> Intent:
        c = self.c
        if self.phase == 'STOP':
            return self.stop(self.reason)
        if not p.connected or p.x:
            return self.stop('手柄断开或按下 X')
        if (len(f.position)!=3 or len(f.forward)!=3 or
            not all(map(isfinite,(now,f.stamp,*f.position,*f.forward,f.gap_mm,p.lx,p.ly,p.rx,p.ry)))
            or f.gap_mm < 0 or abs(hypot(*f.forward)-1) > .001
            or max(map(abs,(p.lx,p.ly,p.rx,p.ry))) > 1.001):
            return self.stop('输入或反馈无效')
        if (not 0 <= now-f.stamp <= c.max_gap_s or
            self.last is not None and not 0 < now-self.last <= c.max_gap_s or
            self.stamp is not None and not 0 <= f.stamp-self.stamp <= c.max_gap_s):
            return self.stop('时序异常或反馈超时')
        self.last, self.stamp = now, f.stamp
        a, b = p.a and not self.previous.a, p.b and not self.previous.b
        self.previous = p
        lx, ly = stick(p.lx,p.ly,c.deadzone)
        rx, ry = stick(p.rx,p.ry,c.deadzone)
        neutral = not any((lx,ly,rx,ry,p.a,p.b,p.lb,p.rb))
        if self.phase == 'MANUAL':
            if not self.armed:
                self.armed = neutral
                return Intent('MANUAL', reason='' if neutral else '请先松开按键并回中')
            if a and not p.b:
                self.start = tuple(f.position)
                self.axis = tuple(v/hypot(*f.forward) for v in f.forward)
                self.phase, self.since = 'ADVANCE', now
            elif p.b:
                return Intent('MANUAL', reason='请先用 A 记录起点')
            else:
                return Intent('MANUAL',(lx,ly,0.),(ry,rx,int(p.rb)-int(p.lb)))
        if self.phase == 'ADVANCE':
            if now-self.since >= c.advance_s:
                return self.stop('前进超时')
            if not b:
                return Intent('ADVANCE',direction=self.axis)
            self.phase, self.since = 'CLOSING', now
            self.samples.clear()
        if self.phase == 'CLOSING':
            if now-self.since >= c.closing_s:
                return self.stop('夹爪反馈未稳定')
            q = self.samples
            if f.stamp > self.since and (not q or f.stamp > q[-1][0]):
                q.append((f.stamp,f.gap_mm))
            while len(q)>1 and f.stamp-q[1][0] >= c.stable_s:
                q.popleft()
            gaps = [v for _,v in q]
            if (len(q)<c.min_samples or f.stamp-q[0][0]<c.stable_s
                or max(gaps)-min(gaps)>c.spread_mm):
                return Intent('CLOSING',grip='CLOSE')
            self.phase, self.since = 'RETURN', now
        if now-self.since >= c.return_s:
            return self.stop('回退超时')
        delta = tuple(u-v for u,v in zip(f.position,self.start))
        along = sum(d*v for d,v in zip(delta,self.axis))
        lateral = dist(delta,tuple(along*v for v in self.axis))
        if hypot(*delta) <= c.tolerance_m:
            self.phase, self.armed = 'MANUAL', False
            return Intent('MANUAL',grip='HOLD',reason='已回到起点')
        if lateral > c.tolerance_m or along <= 0:
            return self.stop('偏离原路径或越过起点')
        return Intent('RETURN',direction=tuple(-v for v in self.axis),
                      target=self.start,grip='HOLD')
