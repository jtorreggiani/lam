% A small geography question grammar using explicit difference lists.
noun_c(country,[countries|T],T).
noun_c(city,[cities|T],T).
noun_c(river,[rivers|T],T).
name_c(france,[france|T],T).
name_c(spain,[spain|T],T).
name_c(europe,[europe|T],T).
verb_c(border,[border|T],T).
verb_c(flow,[flow,through|T],T).
verb_c(in,[are,in|T],T).

object_c(place(P),S,T) :- name_c(P,S,T).
object_c(group(N,Q),[the|S],T) :- noun_c(N,S,U), relative_c(Q,U,T).
relative_c(that(V,O),[that|S],T) :- verb_c(V,S,U), object_c(O,U,T).
relative_c(any,S,S).

question_c(which(N,Q,V,O),[which|S]) :-
    noun_c(N,S,A), relative_c(Q,A,B), verb_c(V,B,C), object_c(O,C,[]).
question_c(count(N,V,O),[how,many|S]) :-
    noun_c(N,S,A), verb_c(V,A,B), object_c(O,B,[]).
question_c(capital(P),[what,is,the,capital,of|S]) :- name_c(P,S,[]).

bench_case(answers(A,B,C,D)) :-
    question_c(A,[which,countries,that,border,france,are,in,europe]),
    question_c(B,[how,many,cities,are,in,the,countries,that,border,spain]),
    question_c(C,[which,rivers,flow,through,the,countries,that,are,in,europe]),
    question_c(D,[what,is,the,capital,of,france]).

reject_c :- question_c(_,[which,cities,are,in,spain,france]), !, fail.
reject_c.
bench_check :- bench_case(R), !,
    R=answers(which(country,that(border,place(france)),in,place(europe)),
              count(city,in,group(country,that(border,place(spain)))),
              which(river,any,flow,group(country,that(in,place(europe)))),
              capital(france)), reject_c.

?- bench_check.
