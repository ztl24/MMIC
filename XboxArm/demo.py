"""Text-only demo with synthetic feedback. Never sends commands to a robot."""
from mapping import Mapper, Pad, Feedback, Intent
import sys, json, time, select

def robot_placeholder(intent: Intent):
    # 对接位置，仅示意。此函数故意不发送任何指令。
    # 机器人团队提供实时 TCP 位姿、末端前向和夹爪反馈，替换下方模拟器。
    # MANUAL 按各自坐标系解释平移、角速度，ADVANCE 保持姿态沿 direction。
    # RETURN 必须用 target 限制终点。CLOSING 时停止移动。
    # CLOSE 是持续状态，避免每帧重启闭合。STOP 要求停止运动和夹爪驱动。
    pass

class Simulation:
    position = (0.,0.,0.)
    gap = 70.
    def update(self, cmd, dt):
        if cmd.grip == 'CLOSE':
            self.gap = max(22.,self.gap-80*dt)
        # Fixed orientation for illustration. Rotation is displayed only.
        direction = cmd.task_xyz if cmd.phase=='MANUAL' else cmd.direction
        step = .05*dt
        if cmd.target is not None:
            from math import dist
            step = min(step,dist(self.position,cmd.target))
        self.position = tuple(a+step*b for a,b in zip(self.position,direction))

def frames(live):
    if live:
        stream = sys.stdin.buffer
        while True:
            if not select.select([stream],[],[],.15)[0]:
                yield time.monotonic(), Pad(connected=False)
                return
            line = stream.readline()
            if not line: return
            yield time.monotonic(), Pad(**json.loads(line))
    else:
        for i in range(170):
            yield i/50, Pad(a=i==5,b=i==55)

if __name__=='__main__':
    live = '--live' in sys.argv
    print('仅模拟，无机器人连接。LS 平移 | RS 旋转 | LB/RB 绕 Z | A 前进 | B 闭爪并返回 | X 停止')
    if live:
        print('等待 Xbox 手柄，请先回中…',flush=True)
        # Wait for a valid first packet before starting the demo clock.
        select.select([sys.stdin.buffer],[],[])
    m, sim, last, shown = Mapper(), Simulation(), None, None
    try:
        for t,p in frames(live):
            f = Feedback(t,sim.position,(0.,0.,1.),sim.gap)
            cmd = m.step(t,p,f)
            robot_placeholder(cmd)
            fmt = lambda v: tuple(round(i,2) for i in v)
            line = (f'{cmd.phase:8} 平移 {fmt(cmd.task_xyz)} 旋转 {fmt(cmd.tool_xyz)} '
                    f'自动方向 {fmt(cmd.direction)} 位置mm {fmt(i*1000 for i in sim.position)} '
                    f'夹爪 {cmd.grip} {sim.gap:.1f}mm {cmd.reason}')
            if line != shown:
                print(line,flush=True)
                shown=line
            if cmd.phase=='STOP': break
            sim.update(cmd,0 if last is None else t-last)
            last=t
    except KeyboardInterrupt:
        pass
    finally:
        robot_placeholder(m.stop('演示结束'))
