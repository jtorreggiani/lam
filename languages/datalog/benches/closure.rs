use lam_datalog::Database;
use std::time::Instant;
fn main() {
    for n in [16, 32, 64] {
        let mut input = "p(X,Z):-p(X,Y),p(Y,Z).".to_string();
        for i in 0..n {
            input.push_str(&format!("p({i},{}).", (i + 1) % n));
        }
        let mut db = Database::parse(&input).unwrap();
        let now = Instant::now();
        db.saturate().unwrap();
        let elapsed = now.elapsed();
        assert_eq!(db.rows("p/2").len(), n * n);
        println!("closure of {n}-vertex ring {elapsed:?}");
    }
}
