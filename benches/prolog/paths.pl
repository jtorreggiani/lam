% Enumerate labelled paths through a layered directed acyclic graph.
edge(a,b,0).
edge(a,c,1).
edge(b,d,0).
edge(b,e,1).
edge(c,d,0).
edge(c,e,1).
edge(d,f,0).
edge(d,g,1).
edge(e,f,0).
edge(e,g,1).
edge(f,h,0).
edge(f,i,1).
edge(g,h,0).
edge(g,i,1).
edge(h,j,0).
edge(h,k,1).
edge(i,j,0).
edge(i,k,1).
edge(j,l,0).
edge(j,m,1).
edge(k,l,0).
edge(k,m,1).
edge(l,n,0).
edge(l,o,1).
edge(m,n,0).
edge(m,o,1).
edge(n,p,0).
edge(n,q,1).
edge(o,p,0).
edge(o,q,1).
edge(p,r,0).
edge(p,s,1).
edge(q,r,0).
edge(q,s,1).
edge(r,t,0).
edge(r,u,1).
edge(s,t,0).
edge(s,u,1).

route(t,[]).
route(u,[]).
route(X,[B|Bs]) :- edge(X,Y,B), route(Y,Bs).
routes(a) :- route(a,_), fail.
routes(a).
show_routes(a) :- route(a,P),write(P),nl,fail.
show_routes(a).

?- routes(a).
