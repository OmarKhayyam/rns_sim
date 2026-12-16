pub mod compute_jaccard {
    use crate::shingler::AnyDocument;
    use gxhash::{HashSet, HashSetExt, HashMap, HashMapExt};
    use rayon::prelude::*; 
    // START
    //WIP - Comment START to END to use this code
    #[derive(Debug)]
    pub struct Slot<'a> {
        similar_pairs: gxhash::HashMap<&'a [u64], Vec<&'a AnyDocument>>
    }

    impl<'a> Slot<'a> {
        pub fn new() -> Self {
            Self { similar_pairs: HashMap::<&'a [u64], Vec<&'a AnyDocument>>::new() }
        }

        pub fn insert(&mut self, key: &'a [u64], doc: &'a AnyDocument) {
            //Returns last document in the vector if insert found a duplicate for the key
            self.similar_pairs.entry(key).and_modify(|v| v.push(doc)).or_insert_with(|| vec![doc]);
        }
    }

    pub struct Bands<'a> {
        slots: Vec<Slot<'a>>,
    }

    impl<'a> Bands<'a> {
        pub fn new(num_bands: usize) -> Self {
            Self{ slots: Vec::<Slot>::with_capacity(num_bands) }
        }
    }

    #[derive(Debug)]
    pub struct Opts { pub shingle_size: u8, pub threshold: f64 }

    impl Default for Opts {
        fn default() -> Self { Opts {shingle_size: 6, threshold: 0.8} }
    }

    fn get_permutations<'a>(docs: &[&'a AnyDocument]) -> Vec<(&'a AnyDocument, &'a AnyDocument)> {
        let numdocs = docs.len();
        let mut op_vec: Vec<(&AnyDocument, &AnyDocument)> = vec![];
        for i in 0..numdocs {
            for j in (i+1)..numdocs {
		//println!("PERMUTATIONS: Doc pair: {}\n{}",&docs[i],&docs[j]);
                op_vec.push((docs[i],docs[j]));
            }
        }
        op_vec
    }

    pub fn identify_similar(doclist: &Vec<&str>, opts: Opts) -> Option<Vec<((String, String), f64)>> {
        // We are assuming 256 slots, with 16 slots each here.
        let mut bands: Bands = Bands::new(16usize);
        // initialize every slot group
        let mut count = 0;
        while count < 16 {
            bands.slots.push(Slot::new());
            count += 1;
        }
        let mut adoclist: Vec<AnyDocument> = doclist.into_iter().map(|d| AnyDocument::new_withfile(String::from(*d), opts.shingle_size)).collect();
        for adoc in adoclist.iter_mut() {
            // process the document to get AnyDocument struct
            let _ = adoc.create_shingles();
            let _ = adoc.compute_minhash_64bit();
        }
        for adoc in adoclist.iter() {
            // add documents to every slot
            for (i,everyslot) in bands.slots.iter_mut().enumerate() {
                everyslot.insert(&adoc.minhashes[i*16..(i+1)*16], adoc);
            }
        }
        // for every slot, find buckets (HashMap elements) that 
        // have more than document with the same key values.
        // get permutations.
        let mut pair_list: Vec<(&AnyDocument, &AnyDocument)> = vec![];
        for everyslot in bands.slots {
            // WIP
            //pair_list.extend(everyslot.similar_pairs.iter().filter(|(_key, value)| value.len() > 1).map(|(k, v)| get_permutations(v)).flatten().collect());
            pair_list.extend(everyslot.similar_pairs.iter().filter(|(_key, value)| value.len() > 1).map(|(k, v)| get_permutations(v)).flatten());
        }
        // Clean up duplicates
        pair_list.sort_unstable();
        pair_list.dedup();
        // for every AnyDocument in the list, now compare the entire minhashes
        // based on the extent of similar hashes, compute the corresponding Jaccard similarity.
        // if a pair exists already, we don't need to compare it again (or add it to the vector).
        let mut similar_files: Vec<((String, String),f64)> = vec![];
        for everypair in pair_list {
            let similarity = everypair.0.minhashes.iter().zip(&everypair.1.minhashes).filter(|msh| *msh.0 == *msh.1).count() as f64/256 as f64;
            if similarity >= opts.threshold {
                    similar_files.push(((String::from(everypair.0.get_filepath()),String::from(everypair.1.get_filepath())),similarity));
            }//256 is size of minhashes
        }
        if similar_files.is_empty(){ None } else { Some(similar_files) }
    }
    // END

    pub fn compute_jaccard_resemblance_document(doc1: Vec<i64>, doc2: Vec<i64>, sh_sz: u8) -> Option<f64> {
        let mut docu1: AnyDocument = AnyDocument::new_document(Some(Box::new(doc1)), sh_sz);
        let mut docu2: AnyDocument = AnyDocument::new_document(Some(Box::new(doc2)), sh_sz);
        let _ = docu1.create_shingles();
        let _ = docu1.compute_hash_64bit();
        let _ = docu2.create_shingles();
        let _ = docu2.compute_hash_64bit();
        let a: HashSet<u64> = docu1.hashes.into_iter().collect();
        let b: HashSet<u64> = docu2.hashes.into_iter().collect();
        let (small, large) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
        let inter = small.intersection(&large).count();
        let union = a.len() + b.len() - inter;
        let jaccard = inter as f64 / union as f64;
        Some(jaccard)
    }

    pub fn compute_jaccard_resemblance_withfile(file1: String, file2: String, sh_sz: u8) -> Option<f64> {
        let mut docu1: AnyDocument = AnyDocument::new_withfile(file1, sh_sz);
        let mut docu2: AnyDocument = AnyDocument::new_withfile(file2, sh_sz);
        let _ = docu1.create_shingles();
        let _ = docu1.compute_hash_64bit();
        let _ = docu2.create_shingles();
        let _ = docu2.compute_hash_64bit();
        let a: HashSet<u64> = docu1.hashes.into_iter().collect();
        let b: HashSet<u64> = docu2.hashes.into_iter().collect();
        if a.is_empty() && b.is_empty() { return None; }
        let (small, large) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
        let inter = small.intersection(&large).count();
        let union = a.len() + b.len() - inter;
        let jaccard = inter as f64 / union as f64;
        Some(jaccard)
    }
}

pub mod shingler {
    use std::fmt;
    use std::fs::File;
    use std::io::Read;
    use std::error::Error;
    //use fancy_regex::Regex; 
    use regex::Regex;
    use unicode_normalization::UnicodeNormalization;
    use rayon::prelude::*; 
    use gxhash::gxhash64; 
    use gxhash::{HashSet, HashSetExt};

    static PAT: &str = r"[\p{L}\p{M}\p{N}]+";

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub struct AnyDocument{
        file_path: Option<String>, //Either file_path has a legit value or input_collection
        input_collection: Option<Box<Vec<i64>>>, // Both can't have a usable value.
        shingle_size: u8,
        shingle_collection: Vec<Vec<u8>>, // We will use a vector of vectors[u8] which will convert
                                          // automatically to &[u8] which gxhash::gxhash64 needs.
        seeds: Vec<usize>,
        pub hashes: Vec<u64>,
        pub minhashes: Vec<u64>,
    }

    impl fmt::Display for AnyDocument {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            let (fl_str, in_coll, sh_sz, shc, sds, hshs, mhshs) = (&self.file_path, &self.input_collection, self.shingle_size, &self.shingle_collection, &self.seeds, &self.hashes, &self.minhashes);
            if let Some(fp) = &self.file_path {
                write!(f, "Input File Path: {}\n", fl_str.as_ref().unwrap())?;
            } else {
                let Some(collection) = in_coll else { todo!() };
                write!(f, "Input Document: {}, {} , {}, {}\n", collection[0], collection[1], collection[2], collection[3])?;
            }
            write!(f, "Shingle Size: {}\n", sh_sz)?;
            if !shc.is_empty() {
                write!(f, "Shingle Collection (preview): {:?}...\n", shc[0])?;
            }
            write!(f, "Number of shingles: {}\n", shc.len())?;
            if !sds.is_empty() {
                write!(f, "Seeds Used (preview): {:?}...\n", sds[0])?;
            }
            write!(f, "Number of seeds: {}\n", sds.len())?;
            if !mhshs.is_empty() {
                write!(f, "Computed Min Hashes (preview): {:?}...\n", mhshs[0])?;
            }
            let _ = write!(f, "Number of Min Hashes: {}\n", mhshs.len());
            if !hshs.is_empty() {
                let _ = write!(f, "Computed Hashes (preview): {:?}...\n", hshs[0])?;
            }
            write!(f, "Number of Hashes: {}\n", hshs.len())
        }
    }

    impl AnyDocument {
        pub fn new_withfile(fpath: String, nsize: u8) -> Self {
            Self { file_path: Some(fpath), input_collection: None, shingle_size: nsize, shingle_collection: vec![], seeds: vec![], hashes: vec![], minhashes: vec![] }
        }

        pub fn new_document(doc: Option<Box<Vec<i64>>>, nsize: u8) -> Self {
            Self { file_path: None, input_collection: doc, shingle_size: nsize, shingle_collection: vec![], seeds: vec![], hashes: vec![], minhashes: vec![] }
        }

        pub fn get_num_shingles(&self) -> usize {
            self.shingle_collection.len()
        }

        pub fn get_num_seeds(&self) -> usize {
            self.seeds.len()
        }

        pub fn get_filepath(&self) -> &str {
            &self.file_path.as_ref().unwrap()
        }

        //WIP
        pub fn create_shingles(&mut self) -> Result<(), Box<dyn Error>> {
            let re: Regex = Regex::new(PAT).unwrap();
            let mut chunks: Vec<&str> = vec![];
            let mut file_contents = String::new();
            if let Some(fl) = &self.file_path {
                let mut file = File::open(&fl).expect("Error: Could not open given file.");
                file.read_to_string(&mut file_contents).expect("Error: Could not read file contents.");
                let re: Regex = Regex::new(PAT).unwrap();
                let mut s: String = file_contents.nfkc().collect();
                s = s.to_lowercase();
                chunks = re.find_iter(&s).map(|m| m.as_str()).collect(); 
                let mut shingle_string: Vec<u8> = vec![];
                let mut large_counter = 0;
                let size = chunks.len() - self.shingle_size as usize + 1;
                while large_counter < size {
                    shingle_string.extend_from_slice(chunks.get(large_counter..(large_counter+self.shingle_size as usize)).unwrap().join(" ").as_bytes());

                    self.shingle_collection.push(shingle_string);
                    shingle_string = vec![];
                    large_counter += 1;
                }
            } else { // When not strings but list like a python list
                let chunks = self.input_collection.as_ref().unwrap();
                let mut large_counter = 0;
                let mut shingle_string: Vec<u8> = vec![];
                let size = chunks.len() - self.shingle_size as usize + 1;
                while large_counter < size {
                    shingle_string.extend(chunks.get(large_counter..(large_counter+self.shingle_size as usize)).unwrap().iter().flat_map(|i| i.to_le_bytes()));
                    self.shingle_collection.push(shingle_string);
                    shingle_string = vec![];
                    large_counter += 1;
                }
            }
            Ok(())
        }

        // This computes the full Jaccard similarity for a document
        // No sampling
        pub fn compute_hash_64bit(&mut self) -> Result<(), Box<dyn Error>> {
            const SEED: i64 = 123;
            self.hashes = self.shingle_collection.par_iter().map(|sh| gxhash::gxhash64(sh, SEED)).collect();
            Ok(())
        }

        pub fn compute_minhash_64bit(&mut self) -> Result<(), Box<dyn Error>> {
            let seeds: Vec<i64>= (123..(123 + 256)).collect();
            if !self.shingle_collection.is_empty() {
                // In the case of the document being too small i.e. generating only about 2-5
                // shingles, the user should ensure that the shingle size (or window as they call it) 
                // is very small, say 1. We are not handling this here rn.
                self.minhashes = seeds.par_iter().map(|&seed| { self.shingle_collection.par_iter().map(|sh| gxhash::gxhash64(sh, seed)).min().unwrap_or(u64::MAX) } ).collect();
                Ok(())
            } else {
                Err("Error: Empty document.".into())
            }
        }

    }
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
    use crate::shingler::AnyDocument;
    use crate::compute_jaccard::compute_jaccard_resemblance_document;
    use crate::compute_jaccard::compute_jaccard_resemblance_withfile;
    use crate::compute_jaccard::identify_similar;
    use crate::compute_jaccard::Opts;

    #[test]
    fn test_getting_ingrams() {
        let test_file = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file.txt";
        let mut nc = NgramCollection::new();
        let _ = nc.get_ngrams_from_file(test_file, 3);
        assert_eq!("abc", nc.get_grams_byindex(0).unwrap());
        assert_eq!("bcd", nc.get_grams_byindex(1).unwrap());
        assert_eq!("cde", nc.get_grams_byindex(2).unwrap());
        assert_eq!("def", nc.get_grams_byindex(3).unwrap());
        assert_eq!("efg", nc.get_grams_byindex(4).unwrap());
        assert_eq!("fgh", nc.get_grams_byindex(5).unwrap());
        assert_eq!("ghi", nc.get_grams_byindex(6).unwrap());
        let mut nc = NgramCollection::new();
        let _ = nc.get_ngrams_from_file(test_file, 1);
        assert_eq!("a", nc.get_grams_byindex(0).unwrap());
        assert_eq!("b", nc.get_grams_byindex(1).unwrap());
        assert_eq!("c", nc.get_grams_byindex(2).unwrap());
        assert_eq!("d", nc.get_grams_byindex(3).unwrap());
        assert_eq!("e", nc.get_grams_byindex(4).unwrap());
        assert_eq!("f", nc.get_grams_byindex(5).unwrap());
        assert_eq!("g", nc.get_grams_byindex(6).unwrap());
        let mut nc = NgramCollection::new();
        let _ = nc.get_ngrams_from_file(test_file, 5);
        assert_eq!("abcde", nc.get_grams_byindex(0).unwrap());
        assert_eq!("bcdef", nc.get_grams_byindex(1).unwrap());
    }

    #[test]
    fn test_anydocument_creation_withfile() {
        let adoc: AnyDocument = AnyDocument::new_withfile(String::from("/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file.txt"), 5);
    }

    #[test]
    fn test_anydocument_creation_document() {
        let doc1 = Box::new((0..200).collect::<Vec<i64>>());
        let adoc: AnyDocument = AnyDocument::new_document(Some(doc1), 5);
    }

    #[test]
    fn test_shingle_creation_document() {
        let doc1 = Box::new((0..20).collect::<Vec<i64>>());
        let mut adoc: AnyDocument = AnyDocument::new_document(Some(doc1), 5);
        let _ = adoc.create_shingles();
        assert_eq!(adoc.get_num_shingles(), 16);
    }

    #[test]
    fn test_shingle_creation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(String::from("/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt"), 5);
        let _ = adoc.create_shingles();
        assert_eq!(adoc.get_num_shingles(), 47);
    }

    #[test]
    fn test_hash_computation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(String::from("/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt"), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_hash_64bit();
        let num_hashes = adoc.hashes.len();
        assert_eq!(num_hashes, 47);
    }

    #[test]
    fn test_hash_computation_withdocument() {
        let doc1 = Box::new((0..20).collect::<Vec<i64>>());
        let mut adoc: AnyDocument = AnyDocument::new_document(Some(doc1), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_hash_64bit();
        assert_eq!(adoc.hashes.len(), 16);
    }

    #[test]
    fn test_minhash_computation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(String::from("/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt"), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_minhash_64bit();
        let num_hashes = adoc.minhashes.len();
        assert_eq!(num_hashes, 256);
    }

    #[test]
    fn test_minhash_computation_withdocument() {
        let doc1 = Box::new((0..20).collect::<Vec<i64>>());
        let mut adoc: AnyDocument = AnyDocument::new_document(Some(doc1), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_minhash_64bit();
        assert_eq!(adoc.minhashes.len(), 256);
    }

    #[test]
    fn test_jaccard_computation_document_50pc_unlike_documents() {
        let doc1 = (0..1000).collect::<Vec<i64>>();
        let doc2 = (0..500).collect::<Vec<i64>>();
        let Some(jcrd) = compute_jaccard_resemblance_document(doc1, doc2, 1) else { todo!() };
        //I don't expect this to be more than 50% similarity.
        assert!(jcrd <= 0.5 && jcrd > 0.45);
    }

    #[test]
    fn test_jaccard_computation_withfile_unlike_files() {
        //These commented files can be considered large files that would result in quite a large
        //numbers of shingles.
        //let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/amusements_in_mathematics.txt";
        //let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ernest_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/dumas_1.txt";
        let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 3) else { todo!() };
        assert!(jcrd <= 0.0);
    }

    #[test]
    fn test_jaccard_computation_withfile_like_files() {
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/doyle_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/doyle_2.txt";
        let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 3) else { todo!() };
        assert_eq!(jcrd, 1.0);
    }

    #[test]
    fn test_jaccard_computation_withfile_sunlike_ss_3_files() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt";
        let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 3) else { todo!() };
        assert!(jcrd > 0.70 && jcrd < 0.79);
    }

    #[test]
    fn test_jaccard_computation_withfile_sunlike_ss_2_files() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt";
        let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) else { todo!() };
        assert!(jcrd > 0.70 && jcrd < 0.80);
    }

    #[test]
    fn test_jaccard_computation_withfile_anypair_ss_2_files() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) else { todo!() };
        //println!("File 1: {}; File 2: {}\nFull Jaccard Similarity Computation: {}", doc1, doc2, jcrd);
        assert_ne!(jcrd, 1.0);
    }

    #[test]
    fn test_jaccard_smallcomputation_like_document() {
        let doc1 = (0..50).collect::<Vec<i64>>();
        let doc2 = (0..50).collect::<Vec<i64>>();
        let Some(jcrd) = compute_jaccard_resemblance_document(doc1, doc2, 1) else { todo!() };
        assert_eq!(jcrd, 1.0);
    }

    #[test]
    fn test_jaccard_microcomputation_document() {
        let doc1: Vec<i64> = vec![2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30];
        let doc2: Vec<i64> = vec![2, 4, 6, 8, 10, 11, 13, 15, 19, 21, 22, 24, 26, 28, 30];
        let Some(jcrd) = compute_jaccard_resemblance_document(doc1, doc2, 1) else { todo!() };
        assert!(jcrd <= 0.5 && jcrd > 0.4)
    }

    //WIP
    #[test]
    fn test_identify_similar_documents() {
        let doclist: Vec<&str> = vec![
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/alex_1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/amusements_in_mathematics.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/doyle_1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/doyle_2.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/dumas_1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/dumas_2.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ernest_1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt"
        ];
        //let tions = Opts::default(); //shingle_size(window) == 6, threshold == 0.8
        //let tions = Opts { threshold: 0.1, ..Default::default() }; //shingle_size(window) == 6, threshold == 0.8
        let tions = Opts { threshold: 0.5, shingle_size: 4 }; //shingle_size(window) == 6, threshold == 0.8
        let Some(similar_objects) = identify_similar(&doclist, tions) else { todo!() };
        //println!("Similar objects\n===============\n{:?}", similar_objects);
        assert_eq!(similar_objects.len(),4);    
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) else { todo!() };
        assert!((similar_objects[3].1 - jcrd).abs() < 0.1)
    }
}
