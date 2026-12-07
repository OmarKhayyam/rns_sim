pub fn add(left: u64, right: u64) -> u64 {
    left + right
}

// Support for unstructured data (ust), specifically,
// free form text.
pub mod ust_support {
    use std::fs::File;
    use std::io::{self, BufRead};
    use std::path::Path;
    use std::path::PathBuf;

    pub struct ngram_collection(Box<Vec<&str>>);
    
    impl ngram_collection {
        pub fn new() -> Self {
            Self { Box::new(vec![]) }
        }

        fn push_ngram(&mut self, ngram: &str) -> Result<(), Box<dyn Error>> {
            self.0.push(String::from(ngram));
            Ok(())
        }

        pub fn get_ngrams_from_file(input_file: &str, nsize: u8) -> Result<(), Box<dyn Error>> {
            if let Ok(lines) = read_lines(input_file)?{
                let last_fewchars: String = String::from("");
                for line in lines.map_while(Result:Ok) {
                    let (mut start, increment) = (0, nsize);
                    let working_string = format!("{last_fewchars}{line}");
                    loop {
                        if let Some(ngram) = working_string.get(start..(start + increment)) {
                            let _ = self.push_ngram(ngram);
                            start += 1;
                        } else {
                            if start < working_string.len() {
                                last_fewchars = String::from(line[start..]);
                            } 
                            break;
                        }
                    }
                }
            } 
            Ok(())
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

    #[test]
    fn it_works() {
        let result = add(2, 2);
        assert_eq!(result, 4);
    }

    #[test]
    fn test_getting_ingrams() {
        //WIP

    }
}
