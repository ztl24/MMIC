import unittest
from mapping import *
from demo import Simulation

class Tests(unittest.TestCase):
    def setUp(self):
        self.m = Mapper()
        self.tick(0)

    def tick(self,i,p=Pad(),gap=22,pos=(0.,0.,0.)):
        return self.m.step(i*.02,p,Feedback(i*.02,pos,(1.,0.,0.),gap))

    def test_manual(self):
        cmd=self.tick(1,Pad(lx=1,ry=-1,lb=True))
        self.assertEqual(cmd.task_xyz,(1,0,0))
        self.assertEqual(cmd.tool_xyz,(-1,0,-1))
        self.assertEqual(self.tick(2,Pad(ly=1,rx=1,rb=True)).tool_xyz,(0,1,1))
        self.assertEqual(self.tick(3,Pad(lx=.08)).task_xyz,ZERO)
        self.assertEqual(self.tick(4,Pad(lb=True,rb=True)).tool_xyz,ZERO)

    def test_full(self):
        origin=(.2,.3,.4)
        self.tick(1,Pad(a=True),pos=origin)
        self.assertEqual(self.tick(2,Pad(ly=1)).direction,(1,0,0))
        for i in range(3,40):
            cmd=self.tick(i,Pad(b=i==3),80-i)
            self.assertEqual(cmd.grip,'CLOSE')
            self.assertEqual(cmd.direction,ZERO)
        for i in range(40,65):
            cmd=self.tick(i,pos=(.3,.3,.4))
        self.assertEqual(cmd.direction,(-1,0,0))
        self.assertEqual(cmd.target,origin)
        self.assertEqual(self.tick(65,pos=origin).phase,'MANUAL')
        self.assertEqual(self.tick(66,Pad(a=True)).phase,'MANUAL')

    def test_disconnect(self):
        self.tick(1,Pad(a=True))
        self.assertEqual(self.tick(2,Pad(connected=False)).phase,'STOP')
        self.assertEqual(self.tick(3,Pad(a=True)).phase,'STOP')

    def test_b_without_a(self):
        self.assertEqual(self.tick(1,Pad(b=True)).grip,'KEEP')
        self.assertEqual(self.tick(2,Pad(a=True,b=True)).phase,'MANUAL')

    def test_stale(self):
        self.assertEqual(self.m.step(.1,Pad(),Feedback(-1,ZERO,(0,0,1),0)).phase,'STOP')

    def test_cross_track(self):
        self.tick(1,Pad(a=True))
        for i in range(2,28):
            cmd=self.tick(i,Pad(b=i==2),pos=(.05,.01,0))
        self.assertEqual(cmd.phase,'STOP')

    def test_timeout(self):
        for i in range(1,505):
            cmd=self.tick(i,Pad(a=i==1))
        self.assertEqual(cmd.phase,'STOP')

    def test_x(self):
        self.assertEqual(self.tick(1,Pad(x=True)).phase,'STOP')

    def test_jitter(self):
        self.tick(1,Pad(a=True))
        for i in range(2,260):
            cmd=self.tick(i,Pad(b=i==2),gap=20+i%2)
            self.assertNotEqual(cmd.phase,'RETURN')
        self.assertEqual(cmd.phase,'STOP')
