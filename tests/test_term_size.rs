use lam::term::Term;

/// Term is copied on every register write, binding, and trail entry, so its
/// size is a performance invariant: the largest variant sets the cost of
/// all of them. Compound(Rc<str>, Rc<[Term]>) = 32 bytes + discriminant.
#[test]
fn term_stays_small() {
    assert!(
        std::mem::size_of::<Term>() <= 40,
        "Term grew to {} bytes — check for a variant larger than Compound",
        std::mem::size_of::<Term>()
    );
    // Option<Term> must stay niche-optimized (no extra word).
    assert_eq!(
        std::mem::size_of::<Option<Term>>(),
        std::mem::size_of::<Term>()
    );
}
