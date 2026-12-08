pub fn add(left: u64, right: u64) -> u64 {
    left + right
}

// Support for unstructured data (ust), specifically,
// free form text.
pub mod ust_support {
    use std::fmt;
    use std::fs::File;
    use std::error::Error;
    use std::io::{self, BufRead};
    use std::path::Path;
    use std::path::PathBuf;
    
    // Rethink use of Vec, HashSet is ideal in this case
    // as we eventually intend to compute unions and intersection
    // with these collections.
    #[derive(Debug)]
    pub struct NgramCollection(Box<Vec<String>>);

    impl fmt::Display for NgramCollection {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            let vec = &self.0;
            write!(f, "[")?;
            for (index, v) in vec.iter().enumerate() {
                if index != 0 { write!(f, ", ")?; }
                write!(f, "{}", v)?;
            }
            write!(f, "]")
        }
    }
    
    impl NgramCollection {
        pub fn new() -> Self {
            Self (Box::new(vec![]))
        }

        fn push_ngram(&mut self, ngram: &str) -> Result<(), Box<dyn Error>> {
            self.0.push(String::from(ngram));
            Ok(())
        }

        pub fn get_ngrams_from_file(&mut self, input_file: &str, nsize: usize) -> Result<(), Box<dyn Error>> {
            if let Ok(lines) = Self::read_lines(input_file){
                let mut last_fewchars: String = String::from("");
                for line in lines {
                    let (mut start, increment) = (0, nsize);
                    let working_string = format!("{last_fewchars}{}", line.as_ref().unwrap());
                    loop {
                        if let Some(ngram) = working_string.get(start..(start + increment)) {
                            let _ = self.push_ngram(ngram);
                            start += 1;
                        } else {
                            if start < working_string.len() {
                                let l = line.unwrap();
                                last_fewchars = String::from(&l[start..]);
                            } 
                            break;
                        }
                    }
                }
//                if last_fewchars.len() != 0 {
//                    let _ = self.push_ngram(&last_fewchars);
//                }
            } 
            Ok(())
        }

        pub fn get_grams_byindex(&self, ind: usize) -> Option<&String> {
            self.0.get(ind)
        }

        fn read_lines<P>(filename: P) -> io::Result<io::Lines<io::BufReader<File>>>
            where P: AsRef<Path>, {
                let file = File::open(filename)?;
                Ok(io::BufReader::new(file).lines())
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ust_support::NgramCollection;

    #[test]
    fn it_works() {
        let result = add(2, 2);
        assert_eq!(result, 4);
    }

    #[test]
    fn test_getting_ingrams() {
        let test_file = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file.txt";
        let mut nc = NgramCollection::new();
        let _ = nc.get_ngrams_from_file(test_file, 3);
        println!("{}", nc);
        assert_eq!("abc", nc.get_grams_byindex(0).unwrap());
        assert_eq!("bcd", nc.get_grams_byindex(1).unwrap());
        assert_eq!("cde", nc.get_grams_byindex(2).unwrap());
        assert_eq!("def", nc.get_grams_byindex(3).unwrap());
        assert_eq!("efg", nc.get_grams_byindex(4).unwrap());
        assert_eq!("fgh", nc.get_grams_byindex(5).unwrap());
        assert_eq!("ghi", nc.get_grams_byindex(6).unwrap());
        let mut nc = NgramCollection::new();
        let _ = nc.get_ngrams_from_file(test_file, 1);
        println!("{}", nc);
        assert_eq!("a", nc.get_grams_byindex(0).unwrap());
        assert_eq!("b", nc.get_grams_byindex(1).unwrap());
        assert_eq!("c", nc.get_grams_byindex(2).unwrap());
        assert_eq!("d", nc.get_grams_byindex(3).unwrap());
        assert_eq!("e", nc.get_grams_byindex(4).unwrap());
        assert_eq!("f", nc.get_grams_byindex(5).unwrap());
        assert_eq!("g", nc.get_grams_byindex(6).unwrap());
        let mut nc = NgramCollection::new();
        let _ = nc.get_ngrams_from_file(test_file, 5);
        println!("{}", nc);
        assert_eq!("abcde", nc.get_grams_byindex(0).unwrap());
        assert_eq!("bcdef", nc.get_grams_byindex(1).unwrap());
    }
}
