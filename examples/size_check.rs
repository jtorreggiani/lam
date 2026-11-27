fn main() {
    println!("Term: {}", std::mem::size_of::<lam::term::Term>());
    println!("Option<Term>: {}", std::mem::size_of::<Option<lam::term::Term>>());
}
