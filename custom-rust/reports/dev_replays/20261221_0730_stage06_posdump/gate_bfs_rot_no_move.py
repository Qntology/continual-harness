src=open(r'C:\Users\lp\AppData\Local\Temp\gate_sim.py',encoding='utf-8-sig').read().split("print('UP to (4,18)")[0]
exec(src)
from collections import deque
rows=[''.join(r) for r in (d['map'].get('porymap') or {}).get('grid')]
objs={(o['current_x'],o['current_y']) for o in (d['map'].get('object_events') or []) if o.get('active')}
def blocked(x,y):
    if y<0 or y>=len(rows) or x<0 or x>=len(rows[y]): return True
    ch=rows[y][x]
    if ch=='#' or (x,y) in objs: return True
    return coll(x,y)!=0
DIRS=[(0,-1),(0,1),(-1,0),(1,0)]
def gate_try(di,tx,ty,ori):
    for gid,gg in enumerate(gates):
        gx,gy=gg[0],gg[1]
        if gx-2<=tx<=gx+1 and gy-2<=ty<=gy+1:
            cx=tx-gx+2; cy=ty-gy+2
            ri=TAB[di][cy][cx]
            if ri!=NONE:
                rd=ri>>4; armInfo=ri&15
                arm=armInfo//2; islong=armInfo%2
                ao=(arm-ori[gid]+4)%4
                if AL[gg[2]][ao][islong]:
                    ap=ACWP if rd==ACW else CWP
                    ok=all(coll(gx+ap[2*((ori[gid]+i)%4)+j][0], gy+ap[2*((ori[gid]+i)%4)+j][1])==0
                           for i in range(4) for j in range(2) if AL[gg[2]][i][j])
                    return ('rotate',gid,rd) if ok else ('block',gid)
    return ('free',)
start=(4,19,tuple(gg[3] for gg in gates))
goals={(15,3),(14,2),(16,2),(15,1)}
q=deque([start]); prev={start:None}; found=None
while q and found is None:
    x,y,ori=q.popleft()
    for di,(dx,dy) in enumerate(DIRS):
        tx,ty=x+dx,y+dy
        if blocked(tx,ty): continue
        ch=rows[ty][tx] if 0<=ty<len(rows) else '#'
        if ch=='↓':
            if di!=1: continue
            ty2=ty+1
            if blocked(tx,ty2): continue
            ns=(tx,ty2,ori)
        else:
            r=gate_try(di,tx,ty,ori)
            if r[0]=='block': continue
            if r[0]=='rotate':
                no=list(ori); no[r[1]]=(no[r[1]]+(1 if r[2]==CW else -1))%4
                ns=(x,y,tuple(no))
            else: ns=(tx,ty,ori)
        if ns not in prev:
            prev[ns]=(x,y,ori,di); q.append(ns)
            if (ns[0],ns[1]) in goals: found=ns; break
print('visited',len(prev),'found',found is not None)
if found:
    path=[]; c=found
    while prev[c]: path.append((c[0],c[1],prev[c][3],c[2])); c=prev[c][:3]
    path.reverse(); print('len',len(path))
    for p in path[:60]: print(p)
