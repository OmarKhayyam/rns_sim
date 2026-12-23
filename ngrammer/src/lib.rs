mod error;
mod document;
mod request;
mod config;
mod UFV2;

pub mod SimilarityComputationAPI {
    use crate::UFV2::UnionFindV2::{
        get_document_clusters_v1,
        get_permutations,
    };
    use crate::shingler::AnyDocument;
    use crate::error;
    use crate::document::{DocumentMetadata, EachDocument, Doc};
    use crate::request::UserRequest;
    use crate::config::Config;
    use crate::compute_jaccard::Opts;
    use gxhash::{HashSet, HashSetExt, HashMap, HashMapExt};
    use rayon::prelude::*; 
    use regex::Regex;
    use std::error::Error;
    use std::io::Read;
    use unicode_normalization::UnicodeNormalization;
    pub use error::SketchError;

    static PAT: &str = r"[\p{L}\p{M}\p{N}]+";

    struct ClusterResult {
        clusters: Vec<Vec<String>>,
        skipped: Vec<String>,
    }

    impl ClusterResult {
        pub fn new() -> Self {
            Self { 
                clusters: vec![],
                skipped: vec![],
            }
        }

        pub fn add_clusters(&mut self, cls: Vec<HashSet<&AnyDocument>>) -> Result<(), SketchError> {
            self.clusters.extend(cls.iter()
                .map(|set| set.iter()
                    .map(|d| d.get_filepath().to_string())
                    .collect(),
                    ));
            Ok(())
        }

        pub fn add_skipped(&mut self, skpd: Vec<String>) -> Result<(), SketchError> {
            self.skipped.extend(skpd);
            Ok(())
        }
    }

    // WIP
    fn preprocess_document(s: &String) -> Option<Vec<String>> {
        // Normalize, tokenize - right now, we are only going to support English
        if s.trim().is_empty() {
            None
        } else {
            let re: Regex = Regex::new(PAT).unwrap();
            let new_s: String = s.nfkc().collect::<String>().to_lowercase();
            let chunks = re.find_iter(&new_s).map(|m| m.as_str().to_owned()).collect(); 
            Some(chunks)
        }
    }

    // WIP
    fn check_if_valid<'a>(t: &String, cfg: &'a Config) -> bool {
        let win = cfg.get_window();
        let thr = cfg.get_threshold();
        if t.len() > win as usize * ((1.0f32 + thr)/(1.0f32 - thr)) as usize {
            true
        } else { false }
    }

    // WIP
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
        let mut ur = UserRequest::new(cfg.clone());
        let mut skipped: Vec<String> = vec![];
        let dmetadata: Vec<DocumentMetadata> = docs.iter().enumerate()
            .filter_map(
                |(i, d)| {
                    // Check to skip a document processing.
                    if check_if_valid(&d.text, ur.get_config()) {
                        Some(DocumentMetadata::new(d, i))
                    } else {
                        skipped.push(d.id.clone());
                        None
                    }
                }
            ).collect();
        ur.doclist.extend(dmetadata.into_iter()
            .zip(docs)
            .map(
                |(dm, d)| EachDocument::new(dm, d)
            ));
            // Populate the documents
            let mut allweneed: Vec<AnyDocument> = ur.doclist.iter()
                .enumerate()
                .map(
                    |(i, dl)| {
                        let mut adoc = AnyDocument::new_withfile(
                            i as u32,
                            dl.get_metadata().get_userdocid(), 
                            cfg.get_window()
                        );
                        if let Some(pp_chunks) = preprocess_document(&dl.adseed) {
                            let mut shingles: Vec<Vec<u8>> = pp_chunks
                                .windows(cfg.get_window() as usize)
                                .map(|w| w.join(" ").into_bytes())
                                .collect();        
                            shingles.sort_unstable();
                            shingles.dedup();
                            let _ = adoc.extend_shingles(shingles);
                        }
                        adoc
                }).collect();
            // WIP - Have to add new code here
            let options = Opts { 
                threshold: ur.get_config().get_threshold() as f64, 
                shingle_size: ur.get_config().get_window(), 
            };
            let mut clustered_docs = get_document_clusters_v1(
                &mut allweneed, options
            )?; 
            // Created ClusterResult
            let mut clustering_results = ClusterResult::new();
            let _ = clustering_results.add_clusters(clustered_docs);
            let _ = clustering_results.add_skipped(skipped);
            Ok(clustering_results)
    }
}

pub mod compute_jaccard {
    use crate::shingler::AnyDocument;
    use std::hash::{Hash, Hasher};
    use gxhash::{HashSet, HashSetExt, HashMap, HashMapExt};
    use rayon::prelude::*; 
    use serde::Serialize;
    use std::error::Error;
    use std::mem;

    #[derive(Debug)]
    pub struct Slot<'a> {
        pub similar_pairs: gxhash::HashMap<&'a [u64], Vec<&'a AnyDocument>>,
    }

    impl<'a> Slot<'a> {
        pub fn new() -> Self {
            Self { 
                similar_pairs: HashMap::<&'a [u64], Vec<&'a AnyDocument>>::new(), 
            }
        }

        pub fn insert(&mut self, key: &'a [u64], doc: &'a AnyDocument) {
            //Returns last document in the vector if insert found a duplicate for the key
            self.similar_pairs.
                entry(key).
                and_modify(|v| v.push(doc)).
                or_insert_with(|| vec![doc]);
        }
    }

    pub struct Bands<'a> {
        pub slots: Vec<Slot<'a>>,
    }

    impl<'a> Bands<'a> {
        pub fn new(num_bands: usize) -> Self {
            Self{ 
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
                threshold: 0.8
            } 
        }
    }
/***START**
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

    #[derive(Serialize)]
    struct AllClusters<'a> {
        pub all_clusters: Vec<Cluster<'a>>,
        all_ids: Vec<u64>,
    }

    impl<'a> AllClusters<'a> {
        fn new() -> Self {
            Self { 
                all_clusters: vec![], 
                all_ids: vec![], 
            }
        }

        pub fn is_empty(&self) -> bool {
            self.all_ids.is_empty()
        }

        pub fn create_new_cluster(
            &mut self, 
            docs: (&'a str, &'a str),
        ) -> Result<(), Box<dyn Error>> {
            let mut new_parent: u64 = 0;
            if !self.all_ids.is_empty() {
                new_parent = self.all_ids[self.all_ids.len() - 1] + 1;
            }
            self.all_ids.push(new_parent);
            self.all_clusters.
                push(Cluster::new(new_parent as usize, docs));
            Ok(())
        }

        pub fn add_node_to_cluster(
            &mut self, 
            cl: usize, 
            nd: &'a str
        ) -> Result<(), Box<dyn Error>> {
            self.all_clusters[cl].add_node(nd)
        }

    }

    #[derive(Serialize)]
    struct Cluster<'a> {
        tombstone: bool,
        parent_id: usize,
        cluster: HashSet<&'a str>,
    }

    impl<'a> Cluster<'a> {
        fn new(p_id: usize, fp: (&'a str, &'a str)) -> Self {
            Self { 
                parent_id: p_id, 
                cluster: HashSet::from([fp.0, fp.1].into_iter().collect()), 
                tombstone: false, 
            }
        }

        pub fn add_node(&mut self, s: &'a str) -> Result<(), Box<dyn Error>> {
            self.cluster.insert(s);
            Ok(())
        }

        pub fn get_size(&self) -> usize {
            self.cluster.len()
        }

        pub fn get_tombstone(&self) -> bool {
            self.tombstone
        }

        pub fn set_tombstone(&mut self) -> Result<(), Box<dyn Error>> {
            self.tombstone = true;
            Ok(())
        }

        pub fn merge(&mut self, c: &mut Cluster<'a>) -> Result<(), Box<dyn Error>> {
            self.cluster.extend(mem::take(&mut c.cluster)); // will this consume c.cluster?
            c.set_tombstone()?;
            Ok(())
        }
    }

    // WIP 
    #[derive(Serialize)]
    struct AllClusters_v1<'a> {
        pub all_clusters: Vec<Cluster_v1<'a>>,
        all_ids: Vec<u64>,
    }

    impl<'a> AllClusters_v1<'a> {
        fn new() -> Self {
            Self { 
                all_clusters: vec![], 
                all_ids: vec![], 
            }
        }

        pub fn is_empty(&self) -> bool {
            self.all_clusters.is_empty() //changed from the original implementation
        }

        pub fn create_new_cluster(
            &mut self, 
            docs: (&'a AnyDocument, &'a AnyDocument),
        ) -> Result<(), Box<dyn Error>> {
            let mut new_parent: u64 = 0;
            if !self.all_ids.is_empty() {
                new_parent = self.all_ids[self.all_ids.len() - 1] + 1;
            }
            self.all_ids.push(new_parent);
            self.all_clusters.
                push(Cluster_v1::new(new_parent as usize, docs));
            Ok(())
        }

        pub fn add_node_to_cluster(
            &mut self, 
            cl: usize, 
            nd: &'a AnyDocument
        ) -> Result<(), Box<dyn Error>> {
            self.all_clusters[cl].add_node(nd)
        }

    }

    // WIP
    #[derive(Serialize)]
    struct Cluster_v1<'a> {
        tombstone: bool,
        parent_id: usize,
        cluster: HashSet<&'a AnyDocument>,
    }

    impl<'a> Cluster_v1<'a> {
        fn new(p_id: usize, fp: (&'a AnyDocument, &'a AnyDocument)) -> Self {
            Self { 
                parent_id: p_id, 
                cluster: HashSet::from([fp.0, fp.1].into_iter().collect()), 
                tombstone: false, 
            }
        }

        pub fn add_node(&mut self, s: &'a AnyDocument) -> Result<(), Box<dyn Error>> {
            self.cluster.insert(s);
            Ok(())
        }

        pub fn get_size(&self) -> usize {
            self.cluster.len()
        }

        pub fn get_tombstone(&self) -> bool {
            self.tombstone
        }

        pub fn set_tombstone(&mut self) -> Result<(), Box<dyn Error>> {
            self.tombstone = true;
            Ok(())
        }

        pub fn merge(&mut self, c: &mut Cluster_v1<'a>) -> Result<(), Box<dyn Error>> {
            self.cluster.extend(mem::take(&mut c.cluster)); // will this consume c.cluster?
            c.set_tombstone()?;
            Ok(())
        }
    }

    fn find_union(ac: &AllClusters_v1, onestr: &str) -> Option<usize> {
        for (i, everycls) in ac.all_clusters.iter().enumerate() {
            if everycls.cluster.contains(onestr) {
                return Some(i);
            } else {
                continue;
            }
        }
        None
    }

    fn find_union_v1(ac: &AllClusters_v1, doc: &AnyDocument) -> Option<usize> {
        ac.all_clusters.iter().position(|c| c.cluster.contains(doc))
    }

    fn add_to_cluster_v1<'a>(
        ac: &mut AllClusters_v1<'a>, 
        oop: (&'a AnyDocument, &'a AnyDocument)
    ) -> Result<(), Box<dyn Error>> {
       if ac.is_empty() {
            ac.create_new_cluster(oop)?;
       } else {
           let one = find_union_v1(ac, oop.0);
           let two = find_union_v1(ac, oop.1);

           match (one, two) {
               (Some(x), Some(y)) if x == y => {
                   ac.add_node_to_cluster(x, oop.0)?;
                   ac.add_node_to_cluster(y, oop.1)?;
               },
               (None, Some(y)) => {
                   ac.add_node_to_cluster(y, oop.0)?;
                   ac.add_node_to_cluster(y, oop.1)?;
               },
               (Some(x), None) => {
                   ac.add_node_to_cluster(x, oop.0)?;
                   ac.add_node_to_cluster(x, oop.1)?;
               },
               (Some(x), Some(y)) if x != y => {
                   let (big, small) = 
                       if ac.all_clusters[x].get_size() > ac.all_clusters[y].get_size() {
                           (x, y)
                       } else {
                           (y, x)
                       };
                   let [b, s] = ac.all_clusters.get_disjoint_mut([big, small])?; // two &mut at once
                   b.merge(s)?;
                   ac.add_node_to_cluster(big, oop.0)?;
                   ac.add_node_to_cluster(big, oop.1)?;
               },
               _ => ac.create_new_cluster(oop)?,
           }
       }
       Ok(())
    }

    fn add_to_cluster<'a>(
        ac: &mut AllClusters<'a>, 
        oop: (&'a str, &'a str)
    ) -> Result<(), Box<dyn Error>> {
       if ac.is_empty() {
            ac.create_new_cluster(oop)?;
       } else {
           let one = find_union(ac, oop.0);
           let two = find_union(ac, oop.1);

           match (one, two) {
               (Some(x), Some(y)) if x == y => {
                   ac.add_node_to_cluster(x, oop.0)?;
                   ac.add_node_to_cluster(y, oop.1)?;
               },
               (None, Some(y)) => {
                   ac.add_node_to_cluster(y, oop.0)?;
                   ac.add_node_to_cluster(y, oop.1)?;
               },
               (Some(x), None) => {
                   ac.add_node_to_cluster(x, oop.0)?;
                   ac.add_node_to_cluster(x, oop.1)?;
               },
               (Some(x), Some(y)) if x != y => {
                   let (big, small) = 
                       if ac.all_clusters[x].get_size() > ac.all_clusters[y].get_size() {
                           (x, y)
                       } else {
                           (y, x)
                       };
                   let [b, s] = ac.all_clusters.get_disjoint_mut([big, small])?; // two &mut at once
                   b.merge(s)?;
                   ac.add_node_to_cluster(big, oop.0)?;
                   ac.add_node_to_cluster(big, oop.1)?;
               },
               _ => ac.create_new_cluster(oop)?,
           }
       }
       Ok(())
    }

    pub fn get_document_clusters(
        doclist: &Vec<&str>, 
        opts: Opts,
    ) -> Result<String, Box<dyn Error>> {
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
                .for_each(|(i, s)| s.insert(&d.minhashes[i*16..(i + 1)*16], d))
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
                .map(|(_k, v)| get_permutations(v))
                .flatten(),
            );
        }
        let mut allc: AllClusters = AllClusters::new();
        for pair in pair_list.iter() {
            add_to_cluster(&mut allc, (pair.0.get_filepath(), pair.1.get_filepath()))?;
        }
        let mut final_clusters: Vec<&HashSet<&str>> = allc
            .all_clusters
            .par_iter()
            .filter(|c| !c.get_tombstone())
            .map(|c| &c.cluster)
            .collect();
        final_clusters.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        let json_clusters = serde_json::to_string(&final_clusters)?;
        Ok(json_clusters)
    }

    // WIP
    //Operates on an entire AnyDocument struct instead of just &strs
    pub fn get_document_clusters_v1(
        doclist: &Vec<AnyDocument>, 
        opts: Opts,
    ) -> Result<Vec<&HashSet<&AnyDocument>>, Box<dyn Error>> {
        // We are assuming 256 slots, with 16 slots each here.
        let mut bands: Bands = Bands::new(16usize);
        // initialize every slot group
        let mut count = 0;
        while count < 16 {
            bands.slots.push(Slot::new());
            count += 1;
        }
        doclist.par_iter_mut().for_each(|d| {
            let _ = d.create_shingles(); 
            let _ = d.compute_minhash_64bit(); 
        });
        doclist.iter().for_each(|d| {
            bands
                .slots
                .par_iter_mut()
                .enumerate()
                .for_each(|(i, s)| s.insert(&d.minhashes[i*16..(i + 1)*16], d))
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
                .map(|(_k, v)| get_permutations(v))
                .flatten(),
            );
        }
        let mut allc: AllClusters_v1 = AllClusters_v1::new();
        for pair in pair_list.iter() {
            // WIP - working here - in add_to_cluster
            add_to_cluster_v1(&mut allc, (pair.0, pair.1))?;
        }
        let mut final_clusters: Vec<&HashSet<&AnyDocument>> = allc
            .all_clusters
            .par_iter()
            .filter(|c| !c.get_tombstone())
            .map(|c| &c.cluster)
            .collect();
        final_clusters.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        Ok(final_clusters)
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
            .map(|i, d| AnyDocument::new_withfile(i as u32, String::from(*d), opts.shingle_size))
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
                .for_each(|(i, s)| s.insert(&d.minhashes[i*16..(i + 1)*16], d))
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
                .map(|(_k, v)| get_permutations(v))
                .flatten(),
            );
        }
        let similar_files: Vec<((String, String),f64)> = pair_list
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
        if similar_files.is_empty(){ 
            None 
        } else { 
            Some(similar_files) 
        }
    }
    // END

    pub fn identify_similar_200seeds(
        doclist: &Vec<&str>, 
        opts: Opts,
    ) -> Option<Vec<((String, String), f64)>> {
        // We are assuming 200 slots, with 20 slots each here.
        let mut bands: Bands = Bands::new(40usize);
        // initialize every slot group
        let mut count = 0;
        while count < 40 {
            bands.slots.push(Slot::new());
            count += 1;
        }
        let mut adoclist: Vec<AnyDocument> = doclist
            .into_par_iter()
            .enumerate()
            .map(|i, d| AnyDocument::new_withfile(i as u32, String::from(*d), opts.shingle_size))
            .collect();
        adoclist.par_iter_mut().for_each(|d| {
            let _ = d.create_shingles(); 
            let _ = d.compute_minhash_64bit_200seeds(); 
        });
        adoclist.iter().for_each(|d| {
            bands
                .slots
                .par_iter_mut()
                .enumerate()
                .for_each(|(i, s)| s.insert(&d.minhashes[i*5..(i + 1)*5], d))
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
                .map(|(_k, v)| get_permutations(v))
                .flatten(),
            );
        }
        let similar_files: Vec<((String, String),f64)> = pair_list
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
        if similar_files.is_empty(){ 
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
        let mut docu1: AnyDocument = AnyDocument::new_document(0 as u32, Some(Box::new(doc1)), sh_sz);
        let mut docu2: AnyDocument = AnyDocument::new_document(0 as u32, Some(Box::new(doc2)), sh_sz);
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
        let inter = small.intersection(&large).count();
        let union = a.len() + b.len() - inter;
        let jaccard = inter as f64 / union as f64;
        Some(jaccard)
    }

    pub fn compute_jaccard_resemblance_withfile(
        file1: String, 
        file2: String, 
        sh_sz: u8,
    ) -> Option<f64> {
        let mut docu1: AnyDocument = AnyDocument::new_withfile(0 as u32, file1, sh_sz);
        let mut docu2: AnyDocument = AnyDocument::new_withfile(1 as u32, file2, sh_sz);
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
        let inter = small.intersection(&large).count();
        let union = a.len() + b.len() - inter;
        let jaccard = inter as f64 / union as f64;
        Some(jaccard)
    }
END****/
}

pub mod shingler {
    use rayon::prelude::*; 
    use regex::Regex;
    use std::error::Error;
    use std::fmt;
    use std::fs::File;
    use std::io::Read;
    use std::hash::{Hash, Hasher};
    use serde::Serialize;
    use unicode_normalization::UnicodeNormalization;

    static PAT: &str = r"[\p{L}\p{M}\p{N}]+";

    #[derive(Debug, Serialize, PartialOrd, Ord)]
    pub struct AnyDocument {
        docid: u32,
        file_path: Option<String>, //Either file_path has a legit value or input_collection
        input_collection: Option<Box<Vec<i64>>>, // Both can't have a usable value.
        shingle_size: u8,
        shingle_collection: Vec<Vec<u8>>, // We will use a vector of vectors[u8] which will convert
        // automatically to &[u8] which gxhash::gxhash64 needs.
        seeds: Vec<usize>,
        pub hashes: Vec<u64>,
        pub minhashes: Vec<u64>,
    }

    impl PartialEq for AnyDocument {
        fn eq(&self, other: &Self) -> bool { self.docid == other.docid}
    }

    impl Eq for AnyDocument {}

    impl Hash for AnyDocument {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.docid.hash(state);          // must use the same field(s) as eq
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
            write!(
                f,
                "Document ID: {}\n",
                did
                )?;
            if let Some(_fp) = &self.file_path {
                write!(
                    f, 
                    "Input File Path: {}\n", 
                    fl_str.as_ref().unwrap()
                )?;
            } else {
                let Some(collection) = in_coll else { todo!() };
                write!(f, 
                    "Input Document: {}, {} , {}, {}\n", 
                    collection[0], collection[1], collection[2], collection[3]
                )?;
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

        pub fn new_document(did: u32, doc: Option<Box<Vec<i64>>>, nsize: u8) -> Self {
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
            &self.file_path.as_ref().unwrap()
        }

        pub fn create_shingles(&mut self) -> Result<(), Box<dyn Error>> {
            let mut chunks: Vec<&str> = vec![];
            let mut file_contents = String::new();
            if let Some(fl) = &self.file_path {
                let mut file = File::open(&fl).expect("Error: Could not open given file.");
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
                            .get(large_counter..(large_counter+self.shingle_size as usize))
                            .unwrap()
                            .join(" ")
                            .as_bytes()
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
                            .get(large_counter..(large_counter+self.shingle_size as usize))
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

        pub fn extend_shingles(&mut self, new_elements: Vec<Vec<u8>>) -> Result<(), Box<dyn Error>>{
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
    /*
    use crate::compute_jaccard::{
        Opts, compute_jaccard_resemblance_document, compute_jaccard_resemblance_withfile,
        get_document_clusters, identify_similar, identify_similar_200seeds,
    };
    */
    use crate::shingler::AnyDocument;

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
            0 as u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file.txt"
                ), 
            5,
        );
    }

    #[test]
    fn test_anydocument_creation_document() {
        let doc1 = Box::new((0..200).collect::<Vec<i64>>());
        let _adoc: AnyDocument = AnyDocument::new_document(0 as u32, Some(doc1), 5);
    }

    #[test]
    fn test_shingle_creation_document() {
        let doc1 = Box::new((0..20).collect::<Vec<i64>>());
        let mut adoc: AnyDocument = AnyDocument::new_document(0 as u32, Some(doc1), 5);
        let _ = adoc.create_shingles();
        assert_eq!(adoc.get_num_shingles(), 16);
    }

    #[test]
    fn test_shingle_creation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(
            0 as u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt"
                ), 
            5,
        );
        let _ = adoc.create_shingles();
        assert_eq!(adoc.get_num_shingles(), 47);
    }

    #[test]
    fn test_hash_computation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(
            0 as u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt"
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
        let doc1 = Box::new((0..20).collect::<Vec<i64>>());
        let mut adoc: AnyDocument = AnyDocument::new_document(0 as u32, Some(doc1), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_hash_64bit();
        assert_eq!(adoc.hashes.len(), 16);
    }

    #[test]
    fn test_minhash_computation_file() {
        let mut adoc: AnyDocument = AnyDocument::new_withfile(
            0 as u32,
            String::from(
                "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/ngram_input_file1.txt"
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
        let doc1 = Box::new((0..20).collect::<Vec<i64>>());
        let mut adoc: AnyDocument = AnyDocument::new_document(0 as u32, Some(doc1), 5);
        let _ = adoc.create_shingles();
        let _ = adoc.compute_minhash_64bit();
        assert_eq!(adoc.minhashes.len(), 256);
    }
/*** START - TESTS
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
        //let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/amusements_in_mathematics.txt";
        //let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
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
        let Some(jcrd) = compute_jaccard_resemblance_document(doc1, doc2, 1) 
        else { 
            todo!() 
        };
        assert_eq!(jcrd, 1.0);
    }

    #[test]
    fn test_jaccard_microcomputation_document() {
        let doc1: Vec<i64> = vec![2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 26, 28, 30];
        let doc2: Vec<i64> = vec![2, 4, 6, 8, 10, 11, 13, 15, 19, 21, 22, 24, 26, 28, 30];
        let Some(jcrd) = 
            compute_jaccard_resemblance_document(doc1, doc2, 1) 
        else { 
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
        //let tions = Opts::default(); //shingle_size(window) == 6, threshold == 0.8
        //let tions = Opts { threshold: 0.1, ..Default::default() }; //shingle_size(window) == 6, threshold == 0.8
        let tions = Opts { 
            threshold: 0.5, 
            shingle_size: 4, 
        }; //shingle_size(window) == 6, threshold == 0.8
        let Some(similar_objects) = identify_similar(&doclist, tions) 
        else { 
            todo!() 
        };
        //println!("IDENTIFY SIMILAR DOCUMENTS: Similar objects\n===============\n{:?}\n", similar_objects);
        assert_eq!(similar_objects.len(), 4);    
        //let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        //let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        //let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) else { todo!() };
    }
/**
    #[test]
    fn test_clustering_documents() {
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
        //let tions = Opts::default(); //shingle_size(window) == 6, threshold == 0.8
        //let tions = Opts { threshold: 0.1, ..Default::default() }; //shingle_size(window) == 6, threshold == 0.8
        let tions = Opts { 
            threshold: 0.5, 
            shingle_size: 4, 
        }; //shingle_size(window) == 6, threshold == 0.8
        let Ok(doc_clusters) = get_document_clusters(&doclist, tions) else { 
            todo!() 
        };
        println!("\n***Test clusters: {doc_clusters}\n");
        let clusters:Vec<Vec<&str>> = serde_json::from_str(&doc_clusters)
            .expect("Error: Could not extract values from JSON string.");
        assert_eq!(clusters.len(), 2);    
        assert_eq!(clusters[0].len(), 3);    
        //let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        //let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        //let Some(jcrd) = compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) else { todo!() };
    }
**/
    #[test]
    fn test_comparison_jaccard_computation_and_minhash() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doclist: Vec<&str> = vec![
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt",
        ];
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt";
        let Some(jcrd1) = 
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) 
        else { 
            todo!() 
        };
        //println!("***Full Jaccard results (jcrd1 - 256): {}", jcrd1);
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        let Some(jcrd2) = 
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) 
        else { 
            todo!() 
        };
        //println!("***Full Jaccard results (jcrd2 - 256): {}", jcrd2);
        let tions = Opts { 
            threshold: 0.5, 
            shingle_size: 2, 
        }; //shingle_size(window) == 6, threshold == 0.8
        let Some(similar_objects) = identify_similar(&doclist, tions) 
        else { 
            todo!() 
        };
        //println!("\nSimilar Objects results(256 - seeds): {:?}", similar_objects);
        //assert!(jcrd1 > 0.70 && jcrd2 < 0.80);
    }

    #[test]
    fn test_comparison_jaccard_computation_and_minhash_200seeds() {
        //These files are unlike, but not a 100%, kroll_1 is 785 characters, and kroll_2 is 608
        //characters.
        let doclist: Vec<&str> = vec![
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt",
            "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt",
        ];
        /***
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_1.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/kroll_2.txt";
        let Some(jcrd1) = 
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) 
        else { 
            todo!() 
        };
        println!("***[kroll] Compare with 200 seeds - Full Jaccard results (jcrd1 - 256): {}", jcrd1);
        ***/
        let doc1 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic.txt";
        let doc2 = "/Users/rahulns/Documents/rust_learning/projects/rns_sim/test_data/game_of_logic_NEW.txt";
        let Some(jcrd2) = 
            compute_jaccard_resemblance_withfile(doc1.to_string(), doc2.to_string(), 2) 
        else { 
            todo!() 
        };
        println!("***[game_of_logic] compare with 200 seeds - Full Jaccard results (jcrd2 - 256): {}", jcrd2);
        let tions = Opts { 
            threshold: 0.1, //so I get to see all results
            shingle_size: 2, // to match above window
        }; 
        let Some(similar_objects) = identify_similar_200seeds(&doclist, tions) 
        //let Some(similar_objects) = identify_similar(&doclist, tions) 
        else { 
            todo!() 
        };
        println!("\nSimilar Objects results (200 - seeds): \n{:?}", similar_objects);
        //assert!(jcrd1 > 0.70 && jcrd2 < 0.80);
    }
END****/
}
