exec(open(r'C:\Users\lp\AppData\Local\Temp\gate_bfs2.py',encoding='utf-8-sig').read().split('start=(4,19')[0])
from collections import deque
start=(4,19,tuple(gg[3] for gg in gates))
goals={(15,3),(14,2),(16,2),(15,1)}
q=deque([start]); prev={start:None}; found=None
while q and found is None:
    x,y,ori=q.popleft()
    for di,(dx,dy) in enumerate(DIRS):
        tx,ty=x+dx,y+dy
        if blocked(tx,ty): continue
        ch=rows[ty][tx]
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
                ns=(tx,ty,tuple(no))   # rotate AND move
            else: ns=(tx,ty,ori)
        if ns not in prev:
            prev[ns]=(x,y,ori,di); q.append(ns)
            if (ns[0],ns[1]) in goals: found=ns; break
print('visited',len(prev),'found',found is not None)
if found:
    path=[]; c=found
    while prev[c]: path.append((c[0],c[1],prev[c][3])); c=prev[c][:3]
    path.reverse(); print('len',len(path)); print(path[:80])
