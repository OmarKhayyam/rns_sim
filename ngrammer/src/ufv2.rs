pub mod union_find_v2 {
    use crate::compute_jaccard::{Bands, Opts, Slot};
    pub use crate::error::SketchError;
    use crate::shingler::AnyDocument;
    use gxhash::{HashMap, HashMapExt, HashSet, HashSetExt};
    use rayon::prelude::*;
    use std::mem;

    pub fn get_permutations<'a>(
        docs: &[&'a AnyDocument],
    ) -> Vec<(&'a AnyDocument, &'a AnyDocument)> {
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

    // WIP
    struct AllClustersV1<'a> {
        pub all_clusters: Vec<ClusterV1<'a>>,
        highest_cid: usize,
        all_ids: HashMap<u32, usize>, //-> AnyDocument.docid, index into all_clusters vector
    }

    impl<'a> AllClustersV1<'a> {
        fn new() -> Self {
            Self {
                all_clusters: vec![],
                highest_cid: 0_usize,
                all_ids: HashMap::new(),
            }
        }

        pub fn is_empty(&self) -> bool {
            self.all_clusters.is_empty() //changed from the original implementation
        }

        pub fn create_new_cluster(
            &mut self,
            docs: (&'a AnyDocument, &'a AnyDocument),
        ) -> Result<(), SketchError> {
            if !self.all_clusters.is_empty() {
                self.highest_cid += 1_usize;
            }
            self.all_ids.insert(docs.0.get_docid(), self.highest_cid);
            self.all_ids.insert(docs.1.get_docid(), self.highest_cid);
            self.all_clusters
                .push(ClusterV1::new(self.highest_cid, docs));
            Ok(())
        }

        pub fn add_node_to_cluster(
            &mut self,
            cl: usize,
            nd: &'a AnyDocument,
        ) -> Result<(), SketchError> {
            self.all_ids.insert(nd.get_docid(), cl);
            self.all_clusters[cl].add_node(nd)
        }

        // This should always be used before merge() in Clusters_V1
        pub fn move_cluster(
            &mut self,
            src_cid: usize,
            dest_cid: usize,
        ) -> Result<(), SketchError> {
            //self.all_ids.values_mut().for_each(|v| *v = dest_cid);
            for d in self.all_clusters[src_cid].cluster.iter() {
                self.all_ids.insert(d.get_docid(), dest_cid);
            }
            Ok(())
        }
    }

    // WIP
    struct ClusterV1<'a> {
        tombstone: bool,
        _parent_id: usize,
        pub cluster: HashSet<&'a AnyDocument>,
    }

    impl<'a> ClusterV1<'a> {
        fn new(p_id: usize, fp: (&'a AnyDocument, &'a AnyDocument)) -> Self {
            Self {
                _parent_id: p_id,
                cluster: HashSet::from([fp.0, fp.1].into_iter().collect()),
                tombstone: false,
            }
        }

        pub fn add_node(&mut self, s: &'a AnyDocument) -> Result<(), SketchError> {
            self.cluster.insert(s);
            Ok(())
        }

        pub fn get_size(&self) -> usize {
            self.cluster.len()
        }

        pub fn get_tombstone(&self) -> bool {
            self.tombstone
        }

        pub fn set_tombstone(&mut self) -> Result<(), SketchError> {
            self.tombstone = true;
            Ok(())
        }

        pub fn merge(&mut self, c: &mut ClusterV1<'a>) -> Result<(), SketchError> {
            self.cluster.extend(mem::take(&mut c.cluster)); // will this consume c.cluster?
            c.set_tombstone()?;
            Ok(())
        }
    }

    fn find_union_v1(ac: &AllClustersV1, doc: &AnyDocument) -> Option<usize> {
        ac.all_ids.get(&doc.get_docid()).copied()
    }

    fn add_to_cluster_v1<'a>(
        ac: &mut AllClustersV1<'a>,
        oop: (&'a AnyDocument, &'a AnyDocument),
    ) -> Result<(), SketchError> {
        if ac.is_empty() {
            ac.create_new_cluster(oop)?;
        } else {
            let one = find_union_v1(ac, oop.0);
            let two = find_union_v1(ac, oop.1);

            match (one, two) {
                (Some(x), Some(y)) if x == y => {}
                (None, Some(y)) => ac.add_node_to_cluster(y, oop.0)?,
                (Some(x), None) => ac.add_node_to_cluster(x, oop.1)?,
                (Some(x), Some(y)) if x != y => {
                    let mut did_we_switch: bool = false;
                    let (big, small) =
                        if ac.all_clusters[x].get_size() > ac.all_clusters[y].get_size() {
                            (x, y)
                        } else {
                            did_we_switch = true;
                            (y, x)
                        };
                    ac.move_cluster(small, big)?;
                    let [b, s] = ac
                        .all_clusters
                        .get_disjoint_mut([big, small])
                        .expect("Error: merge needs two different, valid cluster indices.");
                    b.merge(s)?;
                    //ac.all_clusters[big].merge(&mut ac.all_clusters[small])?;
                    match did_we_switch {
                        true => ac.add_node_to_cluster(big, oop.0)?,
                        false => ac.add_node_to_cluster(big, oop.1)?,
                    }
                }
                _ => ac.create_new_cluster(oop)?,
            }
        }
        Ok(())
    }

    // WIP
    //Operates on an entire AnyDocument struct instead of just &strs
    pub fn get_document_clusters_v1(
        doclist: &mut Vec<AnyDocument>,
        _opts: Opts,
    ) -> Result<Vec<HashSet<&AnyDocument>>, SketchError> {
        // We are assuming 256 slots, with 16 slots each here.
        let mut bands: Bands = Bands::new(16usize);
        // initialize every slot group
        let mut count = 0;
        while count < 16 {
            bands.slots.push(Slot::new());
            count += 1;
        }
        doclist.par_iter_mut().for_each(|d| {
            //let _ = d.create_shingles();  -- We don't need this
            let _ = d.compute_minhash_64bit();
        });
        doclist.iter().for_each(|d| {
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
        let mut allc: AllClustersV1 = AllClustersV1::new();
        for pair in pair_list.iter() {
            //Debugging
            //eprintln!("PAIR {} <-> {}", pair.0.get_filepath(), pair.1.get_filepath());
            add_to_cluster_v1(&mut allc, (pair.0, pair.1))?;
        }
        let mut final_clusters: Vec<HashSet<&AnyDocument>> = allc
            .all_clusters
            .into_par_iter()
            .filter(|c| !c.get_tombstone())
            .map(|c| c.cluster)
            .collect();
        final_clusters.sort_unstable_by_key(|s| std::cmp::Reverse(s.len()));
        Ok(final_clusters)
    }
}
