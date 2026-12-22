import json

NONE=255
def rot(rd, arm, long): return ((rd & 15) << 4) | ((arm & 7) << 1) | (long & 1)
CW=2; ACW=1
# arm layout: [north, east, south, west] x [short, long]
AL=[
 [[1,0],[1,0],[0,0],[0,0]],  # L1
 [[1,1],[1,0],[0,0],[0,0]],  # L2
 [[1,0],[1,1],[0,0],[0,0]],  # L3
 [[1,1],[1,1],[0,0],[0,0]],  # L4
 [[1,0],[1,0],[1,0],[0,0]],  # T1
 [[1,1],[1,0],[1,0],[0,0]],  # T2
 [[1,0],[1,1],[1,0],[0,0]],  # T3
 [[1,0],[1,0],[1,1],[0,0]],  # T4
]
TN=[[NONE]*4,[rot(CW,3,1),rot(CW,3,0),rot(ACW,1,0),rot(ACW,1,1)],[NONE]*4,[NONE]*4]
TS=[[NONE]*4,[NONE]*4,[rot(ACW,3,1),rot(ACW,3,0),rot(CW,1,0),rot(CW,1,1)],[NONE]*4]
TW=[[NONE,rot(ACW,0,1),NONE,NONE],[NONE,rot(ACW,0,0),NONE,NONE],[NONE,rot(CW,2,0),NONE,NONE],[NONE,rot(CW,2,1),NONE,NONE]]
TE=[[NONE,NONE,rot(CW,0,1),NONE],[NONE,NONE,rot(CW,0,0),NONE],[NONE,NONE,rot(ACW,2,0),NONE],[NONE,NONE,rot(ACW,2,1),NONE]]
TAB={0:TN,1:TS,2:TW,3:TE}  # 0=N,1=S,2=W,3=E
ACWP=[(-1,-1),(-1,-2),(0,-1),(1,-1),(0,0),(0,1),(-1,0),(-2,0)]
CWP=[(0,-1),(1,-2),(0,0),(1,0),(-1,0),(-1,1),(-1,-1),(-2,-1)]
gates=[[6,7,5,1],[9,15,5,2],[3,19,5,1],[2,6,4,1],[9,12,4,0],[6,23,4,0],[12,22,4,0],[6,3,3,2]]
# load collision grid from state dump
p='pokemon-emerald-rust/reports/dev_replays/20261221_0730_stage06_posdump/stage_06_trace.jsonl.full/full_000_step584.json'
d=json.load(open(p,encoding='utf-8'))
rt=d['map']['porymap']['raw_tiles']
def coll(x,y):
    if y<0 or y>=len(rt) or x<0 or x>=len(rt[y]): return 1
    return rt[y][x][2]

def has_arm(gid, armInfo):
    g=gates[gid]; arm=armInfo//2; islong=armInfo%2
    ao=(arm-g[3]+4)%4
    return AL[g[2]][ao][islong]

def can_rotate(gid, rd):
    g=gates[gid]; ori=g[3]; shape=g[2]; x,y=g[0],g[1]
    ap = ACWP if rd==ACW else CWP
    for i in range(4):
        for j in range(2):
            ai=2*((ori+i)%4)+j
            if AL[shape][i][j]:
                if coll(x+ap[ai][0], y+ap[ai][1]): return False
    return True

def try_move(direction, x, y):
    # returns ('block', gid) or ('rotate', gid, rd) or ('free',)
    for gid,g in enumerate(gates):
        gx,gy=g[0],g[1]
        if gx-2 <= x <= gx+1 and gy-2 <= y <= gy+1:
            cx=x-gx+2; cy=y-gy+2
            ri=TAB[direction][cy][cx]
            if ri!=NONE:
                rd=ri>>4; armInfo=ri&15
                if has_arm(gid, armInfo):
                    if can_rotate(gid, rd):
                        return ('rotate', gid, rd)
                    return ('block', gid)
    return ('free',)

print('UP to (4,18):', try_move(0,4,18))
print('LEFT to (3,19):', try_move(2,3,19))
print('UP to (2,18):', try_move(0,2,18))
print('RIGHT to (5,19):', try_move(3,5,19))
print('DOWN to (4,20):', try_move(1,4,20))
