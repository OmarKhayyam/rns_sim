pub mod api_errors;
pub mod auth;
pub mod auth_layer;
pub mod config;
pub mod document;
pub mod document_read_errors;
pub mod env_mgmt;
pub mod error;
pub mod handlers;
pub mod limits;
mod request;
pub mod request_types;
pub mod s3_read;
pub mod server;
pub mod storage;
mod ufv2;

pub mod similarity_computation_api {
    use crate::compute_jaccard::Opts;
    use crate::config::Config;
    use crate::document::{Doc, DocumentMetadata, EachDocument};
    use crate::error;
    use crate::request::UserRequest;
    use crate::shingler::AnyDocument;
    use crate::ufv2::union_find_v2::get_document_clusters_v1;
    pub use error::SketchError;
    use gxhash::{HashSet, HashSetExt};
    use rayon::iter::Either;
    use rayon::prelude::*;
    use regex::Regex;
    use serde::Serialize;
    use std::fmt;
    use unicode_normalization::UnicodeNormalization;

    static PAT: &str = r"[\p{L}\p{M}\p{N}]+";

    #[derive(Debug, Serialize)]
    pub struct ClusterResult {
        pub clusters: Vec<Vec<String>>,
        pub skipped: Vec<String>,
    }

    impl Default for ClusterResult {
        fn default() -> Self {
            Self::new()
        }
    }

    impl fmt::Display for ClusterResult {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            for (i, c) in self.clusters.iter().enumerate() {
                let _ = writeln!(f, "Cluster no. {}", i);
                for g in c.iter() {
                    let _ = writeln!(f, "Document ID: {}", g);
                }
            }
            if !self.skipped.is_empty() {
                for sf in self.skipped.iter() {
                    let _ = writeln!(f, "Skipped file Document ID: {}", sf);
                }
            } else {
                let _ = writeln!(f, "No files skipped.");
            }
            write!(f, "")
        }
    }

    impl ClusterResult {
        pub fn new() -> Self {
            Self {
                clusters: vec![],
                skipped: vec![],
            }
        }

        pub fn add_clusters(&mut self, cls: Vec<HashSet<&AnyDocument>>) -> Result<(), SketchError> {
            self.clusters.extend(
                cls.iter()
                    .map(|set| set.iter().map(|d| d.get_filepath().to_string()).collect()),
            );
            Ok(())
        }

        pub fn add_skipped(&mut self, skpd: Vec<String>) -> Result<(), SketchError> {
            self.skipped.extend(skpd);
            Ok(())
        }
    }

    fn preprocess_document(s: &str) -> Option<Vec<String>> {
        // Normalize, tokenize - right now, we are only going to support English
        if s.trim().is_empty() {
            None
        } else {
            let re: Regex = Regex::new(PAT).unwrap();
            let new_s: String = s.nfkc().collect::<String>().to_lowercase();
            let chunks = re
                .find_iter(&new_s)
                .map(|m| m.as_str().to_owned())
                .collect();
            Some(chunks)
        }
    }

    fn min_shingles(cfg: &Config) -> usize {
        let w = cfg.get_window() as f32;
        let t = cfg.get_threshold();
        (w * (1.0 + t) / (1.0 - t)).ceil() as usize
    }

    fn check_if_valid(t: &str, cfg: &Config) -> bool {
        let win = cfg.get_window();
        t.len() > win as usize
    }

    pub fn cluster_docs(docs: &[Doc], cfg: Config) -> Result<ClusterResult, SketchError> {
        if docs.is_empty() {
            return Err(SketchError::EmptyInput);
        }
        let mut seen = HashSet::new();
        for d in docs {
            if !seen.insert(d.id.as_str()) {
                return Err(SketchError::DuplicateId(d.id.clone()));
            }
        }
        cfg.validate()?;

        // From vector of Doc structs create UserRequest
        let mut ur = UserRequest::new(cfg);
        let dmetadata: Vec<(DocumentMetadata, &Doc)> = docs
            .iter()
            .enumerate()
            .map(|(i, d)| (DocumentMetadata::new(d, i), d))
            .collect();
        ur.doclist.extend(
            dmetadata
                .into_iter()
                .map(|(dm, d)| EachDocument::new(dm, d)),
        );
        // Populate the documents
        let (mut allweneed, skipped): (Vec<AnyDocument>, Vec<String>) =
            ur.doclist.par_iter().enumerate().partition_map(|(i, dl)| {
                if !check_if_valid(&dl.adseed, &cfg) {
                    return Either::Right(dl.get_metadata().get_userdocid());
                }
                let w = cfg.get_window();
                let mut shingles: Vec<Vec<u8>> = vec![];
                if let Some(pp_chunks) = preprocess_document(&dl.adseed) {
                    shingles = pp_chunks
                        .windows(cfg.get_window() as usize)
                        .map(|w| w.join(" ").into_bytes())
                        .collect::<Vec<Vec<u8>>>();
                    shingles.sort_unstable();
                    shingles.dedup();
                }
                if shingles.len() < min_shingles(&cfg) {
                    return Either::Right(dl.get_metadata().get_userdocid());
                }
                let mut adoc =
                    AnyDocument::new_withfile(i as u32, dl.get_metadata().get_userdocid(), w);
                let _ = adoc.extend_shingles(shingles);
                Either::Left(adoc)
            });
        //WIP - tech debt, needs to be fixed later
        for (pos, d) in allweneed.iter_mut().enumerate() {
            d.set_docid(pos as u32);
        }
        debug_assert!(
            allweneed
                .iter()
                .enumerate()
                .all(|(p, d)| d.get_docid() as usize == p)
        );

        let options = Opts {
            threshold: ur.get_config().get_threshold() as f64,
            shingle_size: ur.get_config().get_window(),
        };
        let clustered_docs = get_document_clusters_v1(&mut allweneed, options)?;
        // Created ClusterResult
        let mut clustering_results = ClusterResult::new();
        let _ = clustering_results.add_clusters(clustered_docs);
        let _ = clustering_results.add_skipped(skipped);
        Ok(clustering_results)
    }
}

pub mod compute_jaccard {
    use crate::shingler::AnyDocument;
    use gxhash::{HashMap, HashMapExt, HashSet, HashSetExt};
    use rayon::prelude::*;

    #[derive(Debug)]
    pub struct Slot<'a> {
        pub similar_pairs: gxhash::HashMap<&'a [u64], Vec<&'a AnyDocument>>,
    }

    impl<'a> Default for Slot<'a> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<'a> Slot<'a> {
        pub fn new() -> Self {
            Self {
                similar_pairs: HashMap::<&'a [u64], Vec<&'a AnyDocument>>::new(),
            }
        }

        pub fn insert(&mut self, key: &'a [u64], doc: &'a AnyDocument) {
            //Returns last document in the vector if insert found a duplicate for the key
            self.similar_pairs
                .entry(key)
                .and_modify(|v| v.push(doc))
                .or_insert_with(|| vec![doc]);
        }
    }

    pub struct Bands<'a> {
        pub slots: Vec<Slot<'a>>,
    }

    impl<'a> Bands<'a> {
        pub fn new(num_bands: usize) -> Self {
            Self {
                slots: Vec::<Slot>::with_capacity(num_bands),
            }
        }
    }

    #[derive(Debug)]
    pub struct Opts {
        pub shingle_size: u8,
        pub threshold: f64,
    }

    impl Default for Opts {
        fn default() -> Self {
            Opts {
                shingle_size: 6,
                threshold: 0.8,
            }
        }
    }

    fn get_permutations<'a>(docs: &[&'a AnyDocument]) -> Vec<(&'a AnyDocument, &'a AnyDocument)> {
        let numdocs = docs.len();
        let mut op_vec: Vec<(&AnyDocument, &AnyDocument)> = vec![];
        for i in 0..numdocs {
            for j in (i + 1)..numdocs {
                //println!("PERMUTATIONS: Doc pair: {}\n{}",&docs[i],&docs[j]);
                op_vec.push((docs[i], docs[j]));
            }
        }
        op_vec
    }

    pub fn identify_similar(
        doclist: &Vec<&str>,
        opts: Opts,
    ) -> Option<Vec<((String, String), f64)>> {
        // We are assuming 256 slots, with 16 slots each here.
        let mut bands: Bands = Bands::new(16usize);
        // initialize every slot group
        let mut count = 0;
        while count < 16 {
            bands.slots.push(Slot::new());
            count += 1;
        }
        let mut adoclist: Vec<AnyDocument> = doclist
            .into_par_iter()
            .enumerate()
            .map(|(i, d)| AnyDocument::new_withfile(i as u32, String::from(*d), opts.shingle_size))
            .collect();
        adoclist.par_iter_mut().for_each(|d| {
            let _ = d.create_shingles();
            let _ = d.compute_minhash_64bit();
        });
        adoclist.iter().for_each(|d| {
            bands
                .slots
                .par_iter_mut()
                .enumerate()
                .for_each(|(i, s)| s.insert(&d.minhashes[i * 16..(i + 1) * 16], d))
        });
        // for every slot, find buckets (HashMap elements) that
        // have more than document with the same key values.
        // get permutations.
        let mut pair_list: HashSet<(&AnyDocument, &AnyDocument)> = HashSet::new();
        for everyslot in bands.slots {
            pair_list.extend(
                everyslot
                    .similar_pairs
                    .iter()
                    .filter(|(_key, value)| value.len() > 1)
                    .flat_map(|(_k, v)| get_permutations(v)),
            );
        }
        let similar_files: Vec<((String, String), f64)> = pair_list
            .iter()
            .map(|pair| {
                let similarity = pair
                    .0
                    .minhashes
                    .iter()
                    .zip(&pair.1.minhashes)
                    .filter(|msh| *msh.0 == *msh.1)
                    .count() as f64
                    / pair.1.minhashes.len() as f64;
                (similarity >= opts.threshold).then(|| {
                    (
                        (
                            pair.0.get_filepath().to_string(),
                            pair.1.get_filepath().to_string(),
                        ),
                        similarity,
                    )
                })
            })
            .map(|t| t.unwrap())
            .collect();
        if similar_files.is_empty() {
            None
        } else {
            Some(similar_files)
        }
    }

    pub fn compute_jaccard_resemblance_document(
        doc1: Vec<i64>,
        doc2: Vec<i64>,
        sh_sz: u8,
    ) -> Option<f64> {
        let mut docu1: AnyDocument = AnyDocument::new_document(0_u32, Some(doc1), sh_sz);
        let mut docu2: AnyDocument = AnyDocument::new_document(1_u32, Some(doc2), sh_sz);
        let _ = docu1.create_shingles();
        let _ = docu1.compute_hash_64bit();
        let _ = docu2.create_shingles();
        let _ = docu2.compute_hash_64bit();
        let a: HashSet<u64> = docu1.hashes.into_par_iter().collect();
        let b: HashSet<u64> = docu2.hashes.into_par_iter().collect();
        let (small, large) = if a.len() <= b.len() {
            (&a, &b)
        } else {
            (&b, &a)
        };
        let inter = small.intersection(large).count();
        let union = a.len() + b.len() - inter;
        let jaccard = inter as f64 / union as f64;
        Some(jaccard)
    }

    pub fn compute_jaccard_resemblance_withfile(
        file1: String,
        file2: String,
        sh_sz: u8,
    ) -> Option<f64> {
        let mut docu1: AnyDocument = AnyDocument::new_withfile(0_u32, file1, sh_sz);
        let mut docu2: AnyDocument = AnyDocument::new_withfile(1_u32, file2, sh_sz);
        let _ = docu1.create_shingles();
        let _ = docu1.compute_hash_64bit();
        let _ = docu2.create_shingles();
        let _ = docu2.compute_hash_64bit();
        let a: HashSet<u64> = docu1.hashes.into_par_iter().collect();
        let b: HashSet<u64> = docu2.hashes.into_par_iter().collect();
        if a.is_empty() && b.is_empty() {
            return None;
        }
        let (small, large) = if a.len() <= b.len() {
            (&a, &b)
        } else {
            (&b, &a)
        };
        let inter = small.intersection(large).count();
        let union = a.len() + b.len() - inter;
        let jaccard = inter as f64 / union as f64;
        Some(jaccard)
    }
}

pub mod shingler {
    use rayon::prelude::*;
    use regex::Regex;
    use serde::Serialize;
    use std::error::Error;
    use std::fmt;
    use std::fs::File;
    use std::hash::{Hash, Hasher};
    use std::io::Read;
    use unicode_normalization::UnicodeNormalization;

    static PAT: &str = r"[\p{L}\p{M}\p{N}]+";

    #[derive(Debug, Serialize, PartialOrd, Ord)]
    pub struct AnyDocument {
        docid: u32,
        // *IMPORTANT*: In some inputs, if the payload is directly received instead of as a path
        // to a file, the file_path member of this struct serves as the userprovided_docid.
        file_path: Option<String>, //Either file_path has a legit value or input_collection
        input_collection: Option<Vec<i64>>, // Both can't have a usable value.
        shingle_size: u8,
        shingle_collection: Vec<Vec<u8>>, // We will use a vector of vectors[u8] which will convert
        // automatically to &[u8] which gxhash::gxhash64 needs.
        seeds: Vec<usize>,
        pub hashes: Vec<u64>,
        pub minhashes: Vec<u64>,
    }

    impl PartialEq for AnyDocument {
        fn eq(&self, other: &Self) -> bool {
            self.docid == other.docid
        }
    }

    impl Eq for AnyDocument {}

    impl Hash for AnyDocument {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.docid.hash(state); // must use the same field(s) as eq
        }
    }

    impl fmt::Display for AnyDocument {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            let (did, fl_str, in_coll, sh_sz, shc, sds, hshs, mhshs) = (
                &self.docid,
                &self.file_path,
                &self.input_collection,
                self.shingle_size,
                &self.shingle_collection,
                &self.seeds,
                &self.hashes,
                &self.minhashes,
            );
            writeln!(f, "Document ID: {}", did)?;
            if let Some(_fp) = &self.file_path {
                writeln!(f, "Input File Path: {}", fl_str.as_ref().unwrap())?;
            } else {
                let Some(collection) = in_coll else { todo!() };
                writeln!(
                    f,
                    "Input Document: {}, {} , {}, {}",
                    collection[0], collection[1], collection[2], collection[3]
                )?;
            }
            writeln!(f, "Shingle Size: {}", sh_sz)?;
            if !shc.is_empty() {
                writeln!(f, "Shingle Collection (preview): {:?}...", shc[0])?;
            }
            writeln!(f, "Number of shingles: {}", shc.len())?;
            if !sds.is_empty() {
                writeln!(f, "Seeds Used (preview): {:?}...", sds[0])?;
            }
            writeln!(f, "Number of seeds: {}", sds.len())?;
            if !mhshs.is_empty() {
                writeln!(f, "Computed Min Hashes (preview): {:?}...", mhshs[0])?;
            }
            let _ = writeln!(f, "Number of Min Hashes: {}", mhshs.len());
            if !hshs.is_empty() {
                writeln!(f, "Computed Hashes (preview): {:?}...", hshs[0])?;
            }
            writeln!(f, "Number of Hashes: {}", hshs.len())
        }
    }

    impl AnyDocument {
        pub fn new_withfile(did: u32, fpath: String, nsize: u8) -> Self {
            Self {
                docid: did,
                file_path: Some(fpath),
                input_collection: None,
                shingle_size: nsize,
                shingle_collection: vec![],
                seeds: vec![],
                hashes: vec![],
                minhashes: vec![],
            }
        }

        pub fn new_document(did: u32, doc: Option<Vec<i64>>, nsize: u8) -> Self {
            Self {
                docid: did,
                file_path: None,
                input_collection: doc,
                shingle_size: nsize,
                shingle_collection: vec![],
                seeds: vec![],
                hashes: vec![],
                minhashes: vec![],
            }
        }

        pub fn get_docid(&self) -> u32 {
            self.docid
        }

        pub fn get_num_shingles(&self) -> usize {
            self.shingle_collection.len()
        }

        pub fn get_num_seeds(&self) -> usize {
            self.seeds.len()
        }

        pub fn get_filepath(&self) -> &str {
            self.file_path.as_ref().unwrap()
        }

        pub fn set_docid(&mut self, newid: u32) {
            self.docid = newid
        }

        pub fn create_shingles(&mut self) -> Result<(), Box<dyn Error>> {
            let mut chunks: Vec<&str> = vec![];
            let mut file_contents = String::new();
            if let Some(fl) = &self.file_path {
                let mut file = File::open(fl).expect("Error: Could not open given file.");
                file.read_to_string(&mut file_contents)
                    .expect("Error: Could not read file contents.");
                let re: Regex = Regex::new(PAT).unwrap();
                let mut s: String = file_contents.nfkc().collect();
                s = s.to_lowercase();
                chunks = re.find_iter(&s).map(|m| m.as_str()).collect();
                let mut shingle_string: Vec<u8> = vec![];
                let mut large_counter = 0;
                let size = chunks.len() - self.shingle_size as usize + 1;
                while large_counter < size {
                    shingle_string.extend_from_slice(
                        chunks
                            .get(large_counter..(large_counter + self.shingle_size as usize))
                            .unwrap()
                            .join(" ")
                            .as_bytes(),
                    );
                    self.shingle_collection.push(shingle_string);
                    shingle_string = vec![];
                    large_counter += 1;
                }
            } else {
                // When not strings but list like a python list
                let chunks = self.input_collection.as_ref().unwrap();
                let mut large_counter = 0;
                let mut shingle_string: Vec<u8> = vec![];
                let size = chunks.len() - self.shingle_size as usize + 1;
                while large_counter < size {
                    shingle_string.extend(
                        chunks
                            .get(large_counter..(large_counter + self.shingle_size as usize))
                            .unwrap()
                            .iter()
                            .flat_map(|i| i.to_le_bytes()),
                    );
                    self.shingle_collection.push(shingle_string);
                    shingle_string = vec![];
                    large_counter += 1;
                }
            }
            Ok(())
        }

        pub fn extend_shingles(
            &mut self,
            new_elements: Vec<Vec<u8>>,
        ) -> Result<(), Box<dyn Error>> {
            self.shingle_collection.extend(new_elements);
            Ok(())
        }

        // This computes the full Jaccard similarity for a document
        // No sampling
        pub fn compute_hash_64bit(&mut self) -> Result<(), Box<dyn Error>> {
            const SEED: i64 = 123;
            self.hashes = self
                .shingle_collection
                .par_iter()
                .map(|sh| gxhash::gxhash64(sh, SEED))
                .collect();
            Ok(())
        }

        pub fn compute_minhash_64bit(&mut self) -> Result<(), Box<dyn Error>> {
            let seeds: Vec<i64> = (123..(123 + 256)).collect();
            if !self.shingle_collection.is_empty() {
                // In the case of the document being too small i.e. generating only about 2-5
                // shingles, the user should ensure that the shingle size (or window as they call it)
                // is very small, say 1. We are not handling this here rn.
                self.minhashes = seeds
                    .iter()
                    .map(|&seed| {
                        self.shingle_collection
                            .par_iter()
                            .map(|sh| gxhash::gxhash64(sh, seed))
                            .min()
                            .unwrap_or(u64::MAX)
                    })
                    .collect();
                Ok(())
            } else {
                Err("Error: Empty document.".into())
            }
        }

        pub fn compute_minhash_64bit_200seeds(&mut self) -> Result<(), Box<dyn Error>> {
            let seeds: Vec<i64> = (123..(123 + 200)).collect();
            if !self.shingle_collection.is_empty() {
                // In the case of the document being too small i.e. generating only about 2-5
                // shingles, the user should ensure that the shingle size (or window as they call it)
                // is very small, say 1. We are not handling this here rn.
                self.minhashes = seeds
                    .iter()
                    .map(|&seed| {
                        self.shingle_collection
                            .par_iter()
                            .map(|sh| gxhash::gxhash64(sh, seed))
                            .min()
                            .unwrap_or(u64::MAX)
                    })
                    .collect();
                Ok(())
            } else {
                Err("Error: Empty document.".into())
            }
        }
    }
}

// Support for unstructured data (ust), specifically,
// free form text.
/*******START - Hiding this support for now.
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
END *******/
#[cfg(test)]
mod tests {
    use crate::compute_jaccard::{
        Opts, compute_jaccard_resemblance_document, compute_jaccard_resemblance_withfile,
        identify_similar,
    };
    use crate::config::Config;
    use crate::document::Doc;
    use crate::shingler::AnyDocument;
    use crate::similarity_computation_api::cluster_docs;
    use rand::{SeedableRng, rngs::StdRng, seq::SliceRandom};
    use std::collections::{BTreeMap, BTreeSet};

    /*****START - Hiding Ngram support.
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
    END *********/

    #[test]
    fn test_anydocument_creation_withfile() {
        let _adoc: AnyDocument = AnyDocument::new_withfile(
            0_u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file.txt",
            ),
            5,
        );
    }

    #[test]
    fn test_anydocument_creation_document() {
        let doc1 = (0..200).collect::<Vec<i64>>();
        let _adoc: AnyDocument = AnyDocument::new_document(0_u32, Some(doc1), 5);
    }

    #[test]
    fn test_shingle_creation_document() {
        let doc1 = (0..20).collect::<Vec<i64>>();
        let mut adoc: AnyDocument = AnyDocument::new_document(0_u32, Some(doc1), 5);
        let _ = adoc.create_shingles();
        assert_eq!(adoc.get_num_shingles(), 16);
    }

    #[test]
    fn test_shingle_creation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(
            0_u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt",
            ),
            5,
        );
        let _ = adoc.create_shingles();
        assert_eq!(adoc.get_num_shingles(), 47);
    }

    #[test]
    fn test_hash_computation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(
            0_u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt",
            ),
            5,
        );
        let _ = adoc.create_shingles();
        let _ = adoc.compute_hash_64bit();
        let num_hashes = adoc.hashes.len();
        assert_eq!(num_hashes, 47);
    }

    #[test]
    fn test_hash_computation_withdocument() {
        let doc1 = (0..20).collect::<Vec<i64>>();
        let mut adoc: AnyDocument = AnyDocument::new_document(0_u32, Some(doc1), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_hash_64bit();
        assert_eq!(adoc.hashes.len(), 16);
    }

    #[test]
    fn test_minhash_computation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(
            0_u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt",
            ),
            5,
        );
        let _ = adoc.create_shingles();
        let _ = adoc.compute_minhash_64bit();
        let num_hashes = adoc.minhashes.len();
        assert_eq!(num_hashes, 256);
    }

    #[test]
    fn test_minhash_computation_withdocument() {
        let doc1 = (0..20).collect::<Vec<i64>>();
        let mut adoc: AnyDocument = AnyDocument::new_document(0_u32, Some(doc1), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_minhash_64bit();
        assert_eq!(adoc.minhashes.len(), 256);
    }

    #[test]
    fn test_jaccard_computation_document_50pc_unlike_documents() {
        let doc1 = (0..1000).collect::<Vec<i64>>();
        let doc2 = (0..500).collect::<Vec<i64>>();
        let Some(jcrd) = compute_jaccard_resemblance_document(doc1, doc2, 1) else {
            todo!()
        };
        //I don't expect this to be more than 50% similarity.
        assert!(jcrd <= 0.5 && jcrd > 0.45);
    }

    #[test]
    fn test_jaccard_computation_withfile_unlike_files() {
        //These commented files can be considered large files that would result in quite a large
        //numbers of shingles.
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ernest_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/dumas_1.txt";
        let Some(jcrd) =
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 3)
        else {
            todo!()
        };
        assert!(jcrd <= 0.0);
    }

    #[test]
    fn test_jaccard_computation_withfile_like_files() {
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/doyle_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/doyle_2.txt";
        let Some(jcrd) =
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 3)
        else {
            todo!()
        };
        assert_eq!(jcrd, 1.0);
    }

    #[test]
    fn test_jaccard_computation_withfile_sunlike_ss_3_files() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt";
        let Some(jcrd) =
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 3)
        else {
            todo!()
        };
        assert!(jcrd > 0.70 && jcrd < 0.79);
    }

    #[test]
    fn test_jaccard_computation_withfile_sunlike_ss_2_files() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt";
        let Some(jcrd) =
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2)
        else {
            todo!()
        };
        assert!(jcrd > 0.70 && jcrd < 0.80);
    }

    #[test]
    fn test_jaccard_computation_withfile_anypair_ss_2_files() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        let doc2 =
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        let Some(jcrd) =
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2)
        else {
            todo!()
        };
        //println!("File 1: {}; File 2: {}\nFull Jaccard Similarity Computation: {}", doc1, doc2, jcrd);
        assert_ne!(jcrd, 1.0);
    }

    #[test]
    fn test_jaccard_smallcomputation_like_document() {
        let doc1 = (0..50).collect::<Vec<i64>>();
        let doc2 = (0..50).collect::<Vec<i64>>();
        let Some(jcrd) = compute_jaccard_resemblance_document(doc1, doc2, 1) else {
            todo!()
        };
        assert_eq!(jcrd, 1.0);
    }

    #[test]
    fn test_jaccard_microcomputation_document() {
        let doc1: Vec<i64> = vec![2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30];
        let doc2: Vec<i64> = vec![2, 4, 6, 8, 10, 11, 13, 15, 19, 21, 22, 24, 26, 28, 30];
        let Some(jcrd) = compute_jaccard_resemblance_document(doc1, doc2, 1) else {
            todo!()
        };
        assert!(jcrd <= 0.5 && jcrd > 0.4)
    }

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
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt",
        ];
        let tions = Opts {
            threshold: 0.5,
            shingle_size: 4,
        }; //shingle_size(window) == 6, threshold == 0.8
        let Some(similar_objects) = identify_similar(&doclist, tions) else {
            todo!()
        };
        assert_eq!(similar_objects.len(), 4);
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        let doc2 =
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        let Some(jcrd) =
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2)
        else {
            todo!()
        };
        if let Some(idx) = similar_objects
            .iter()
            .position(|((a, b), _)| (a == doc1 && b == doc2) || (a == doc2 && b == doc1))
        {
            assert!((similar_objects[idx].1 - jcrd).abs() < 0.05);
        } else {
            todo!()
        };
    }

    // Checks every document's placement against the expected answer.
    // Returns a list of problems; empty means everything is right.
    fn check_placements(
        got_clusters: &[Vec<String>],
        got_skipped: &[String],
        expected_clusters: &[Vec<&str>],
        expected_skipped: &[&str],
        all_ids: &[String],
    ) -> Vec<String> {
        let mut problems = Vec::new();

        // Where each document *should* be: Some(cluster number), or None for "on its own".
        let mut expected_home: BTreeMap<&str, Option<usize>> =
            all_ids.iter().map(|id| (id.as_str(), None)).collect();
        for (ci, c) in expected_clusters.iter().enumerate() {
            for &id in c {
                expected_home.insert(id, Some(ci));
            }
        }
        let expected_skipped: BTreeSet<&str> = expected_skipped.iter().copied().collect();

        // Where each document *was* put. Also catches a document reported more than once.
        let mut seen: BTreeMap<String, String> = BTreeMap::new(); // id → "cluster N" or "skipped"
        let mut place = |id: &str, where_: String, problems: &mut Vec<String>| {
            if let Some(prev) = seen.insert(id.to_string(), where_.clone()) {
                problems.push(format!("{id}: reported twice ({prev} and {where_})"));
            }
        };

        for (gi, c) in got_clusters.iter().enumerate() {
            for id in c {
                place(id, format!("cluster {gi}"), &mut problems);
            }

            // All members of one result cluster must share one expected cluster.
            let homes: BTreeSet<Option<usize>> = c
                .iter()
                .map(|id| expected_home.get(id.as_str()).copied().flatten())
                .collect();
            if homes.len() > 1 || homes.contains(&None) {
                problems.push(format!(
                    "cluster {gi} mixes documents that should not be together: {c:?}"
                ));
            }
        }
        for id in got_skipped {
            place(id, "skipped".to_string(), &mut problems);
        }

        // Each expected cluster must appear as exactly one result cluster, complete.
        for (ci, exp) in expected_clusters.iter().enumerate() {
            let exp_set: BTreeSet<&str> = exp.iter().copied().collect();
            let matching: Vec<&Vec<String>> = got_clusters
                .iter()
                .filter(|c| c.iter().any(|id| exp_set.contains(id.as_str())))
                .collect();
            match matching.as_slice() {
                [] => problems.push(format!("expected cluster {ci} {exp:?} is missing entirely")),
                [one] => {
                    let got_set: BTreeSet<&str> = one.iter().map(|s| s.as_str()).collect();
                    for id in exp_set.difference(&got_set) {
                        problems.push(format!("{id}: should be with {exp:?}, but isn't"));
                    }
                }
                many => problems.push(format!(
                    "expected cluster {ci} {exp:?} is split into {} pieces: {many:?}",
                    many.len()
                )),
            }
        }

        // Skipped documents, and documents that went missing.
        for &id in &expected_skipped {
            if seen.get(id).map(String::as_str) != Some("skipped") {
                problems.push(format!(
                    "{id}: should be skipped, but was {:?}",
                    seen.get(id)
                ));
            }
        }
        for id in got_skipped {
            if !expected_skipped.contains(id.as_str()) {
                problems.push(format!("{id}: skipped, but shouldn't be"));
            }
        }
        for id in all_ids {
            let home = expected_home[id.as_str()];
            if home.is_none()
                && !expected_skipped.contains(id.as_str())
                && let Some(w) = seen.get(id.as_str())
            {
                problems.push(format!("{id}: should be on its own, but was put in {w}"));
            }
        }
        problems
    }

    fn get_docs(strvec: &[&str]) -> Option<Vec<Doc>> {
        let mut docs: Vec<Doc> = vec![];
        if strvec.is_empty() {
            None
        } else {
            for strng in strvec {
                let file_contents = std::fs::read_to_string(strng)
                    .unwrap_or_else(|e| panic!("could not read {strng:?}: {e}"));
                docs.push(Doc::new(
                    file_contents,
                    false,
                    strng.rsplit('/').next().unwrap().to_string(),
                ));
            }
            Some(docs)
        }
    }

    #[test]
    fn test_cluster_docs() {
        // Will use this vector of files to create struct Doc s
        let doclist: Vec<&str> = vec![
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/01_lighthouse.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/10_sourdough_first_half.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/02_lighthouse_formatting.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/11_monsoon.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/03_lighthouse_light_edits.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/12_monsoon_with_header.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/04_lighthouse_paragraphs_swapped.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/13_chess.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/05_lighthouse_heavy_rewrite.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/14_chess_edit_step1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/06_lighthouse_same_topic_different_text.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/15_chess_edit_step2.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/07_sourdough.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/16_chess_edit_step3.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/08_sourdough_appended.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/17_too_short.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/09_sourdough_typos.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/minhash_test_docs/18_empty.txt",
        ];
        let docs: Vec<Doc> =
            get_docs(&doclist).expect("No documents found. Probably an empty list.");

        let all_ids: Vec<String> = docs.iter().map(|d| d.id.clone()).collect();

        let tions = Opts {
            threshold: 0.8,
            shingle_size: 3,
        };
        for seed in 0..20u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let mut docs_rnd = docs.clone();
            docs_rnd.shuffle(&mut rng);
            if let Ok(cr) = cluster_docs(
                &docs_rnd,
                Config::new(tions.shingle_size, tions.threshold as f32),
            ) {
                let problems = check_placements(
                    &cr.clusters,
                    &cr.skipped,
                    &[
                        vec![
                            "13_chess.txt",
                            "14_chess_edit_step1.txt",
                            "15_chess_edit_step2.txt",
                            "16_chess_edit_step3.txt",
                        ],
                        vec![
                            "01_lighthouse.txt",
                            "02_lighthouse_formatting.txt",
                            "03_lighthouse_light_edits.txt",
                            "04_lighthouse_paragraphs_swapped.txt",
                        ],
                        vec![
                            "07_sourdough.txt",
                            "08_sourdough_appended.txt",
                            "09_sourdough_typos.txt",
                        ],
                        vec!["11_monsoon.txt", "12_monsoon_with_header.txt"],
                    ],
                    &["17_too_short.txt", "18_empty.txt"],
                    &all_ids,
                );
                assert!(
                    problems.is_empty(),
                    "placement problems:\n  {}",
                    problems.join("\n  ")
                );
            } else {
                todo!("Unit test failed: cluster_docs()s call failed.");
            }
        }
    }
}
