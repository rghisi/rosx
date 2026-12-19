use alloc::vec::Vec;
use ip_protocol::wire::KIND_ALL;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Claimed;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct Entry<C> {
    connection: C,
    icmp_kind: u8,
    protocol: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subscribers<C: Copy + PartialEq> {
    entries: Vec<Entry<C>>,
}

impl<C: Copy + PartialEq> Subscribers<C> {
    pub fn new() -> Subscribers<C> {
        Subscribers { entries: Vec::new() }
    }

    pub fn subscribe(&mut self, connection: C, icmp_kind: u8) {
        match self
            .entries
            .iter_mut()
            .find(|entry| entry.connection == connection)
        {
            Some(entry) => entry.icmp_kind = icmp_kind,
            None => self.entries.push(Entry {
                connection,
                icmp_kind,
                protocol: None,
            }),
        }
    }

    pub fn claim(&mut self, connection: C, protocol: u8) -> Result<(), Claimed> {
        if self
            .entries
            .iter()
            .any(|entry| entry.protocol == Some(protocol) && entry.connection != connection)
        {
            return Err(Claimed);
        }
        match self
            .entries
            .iter_mut()
            .find(|entry| entry.connection == connection)
        {
            Some(entry) => entry.protocol = Some(protocol),
            None => self.entries.push(Entry {
                connection,
                icmp_kind: KIND_ALL,
                protocol: Some(protocol),
            }),
        }
        Ok(())
    }

    pub fn recipients(&self, protocol: u8, icmp_kind: u8) -> impl Iterator<Item = C> + '_ {
        self.entries
            .iter()
            .filter(move |entry| entry_wants(entry, protocol, icmp_kind))
            .map(|entry| entry.connection)
    }

    pub fn every(&self) -> impl Iterator<Item = C> + '_ {
        self.entries.iter().map(|entry| entry.connection)
    }

    pub fn drop_connection(&mut self, connection: C) {
        self.entries.retain(|entry| entry.connection != connection);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn entry_wants<C>(entry: &Entry<C>, protocol: u8, icmp_kind: u8) -> bool {
    match entry.protocol {
        Some(claimed) => claimed == protocol && protocol != 1,
        None => entry.icmp_kind == KIND_ALL || (protocol == 1 && entry.icmp_kind == icmp_kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    type Table = Subscribers<u32>;

    #[test]
    fn a_claimant_gets_only_its_protocol_and_no_icmp() {
        let mut table = Table::new();
        assert!(table.claim(1, 6).is_ok());
        assert_eq!(
            table.recipients(6, 0).collect::<Vec<_>>(),
            vec![1]
        );
        assert!(table.recipients(1, 0).next().is_none());
        assert!(table.recipients(17, 0).next().is_none());
    }

    #[test]
    fn a_second_claimant_of_a_claimed_protocol_is_refused() {
        let mut table = Table::new();
        assert!(table.claim(1, 6).is_ok());
        assert_eq!(table.claim(2, 6), Err(Claimed));
        assert!(table.claim(2, 17).is_ok());
        assert_eq!(table.recipients(6, 0).collect::<Vec<_>>(), vec![1]);
        assert_eq!(table.recipients(17, 0).collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn the_same_connection_re_claiming_is_idempotent() {
        let mut table = Table::new();
        assert!(table.claim(1, 6).is_ok());
        assert!(table.claim(1, 6).is_ok());
        assert!(table.claim(1, 6).is_ok());
        assert_eq!(table.recipients(6, 0).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn kind_all_subscribers_still_get_claimed_traffic() {
        let mut table = Table::new();
        table.subscribe(2, KIND_ALL);
        assert!(table.claim(1, 6).is_ok());
        assert_eq!(
            table.recipients(6, 0).collect::<Vec<_>>(),
            vec![2, 1]
        );
        assert_eq!(
            table.recipients(1, 8).collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn dropping_a_connection_frees_its_claim() {
        let mut table = Table::new();
        assert!(table.claim(1, 6).is_ok());
        table.drop_connection(1);
        assert!(table.claim(2, 6).is_ok());
        assert_eq!(table.recipients(6, 0).collect::<Vec<_>>(), vec![2]);
        assert!(table.is_empty() == false);
        table.drop_connection(2);
        assert!(table.is_empty());
    }

    #[test]
    fn a_kind_filter_gets_no_non_icmp_datagram() {
        let mut table = Table::new();
        table.subscribe(1, 0);
        table.subscribe(2, KIND_ALL);
        assert_eq!(table.recipients(6, 0).collect::<Vec<_>>(), vec![2]);
        assert_eq!(table.recipients(1, 0).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(table.recipients(1, 8).collect::<Vec<_>>(), vec![2]);
    }
}

