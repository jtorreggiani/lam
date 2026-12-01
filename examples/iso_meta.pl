% Meta-calls and explicit exception recovery. Not a full ISO-compliance claim.
color(red).
color(blue).
run(Goal) :- Goal.

main :-
    call(color, X),
    run((X = blue -> write(X); write(other))), nl,
    catch((Y = temporary, throw(found(Y))), found(Value),
          (var(Y), write(Value))), nl,
    catch(call(1), error(type_error(callable, 1), _), write(recovered)), nl.
