use super::*;

impl World {
    /// The owner asks job `J` about `order`, as `plugin`'s workload.
    pub fn enqueue<J: WorthJob<Answer = Filing>>(
        &self,
        plugin: &Plugin,
        order: u64,
    ) -> Result<JobId, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        let authority = JobAuthority::Workload(plugin.installed.principal());
        self.enqueue_for::<J>(authority, order)
    }

    /// The owner asks job `J` about `order`, on `authority`.
    pub fn enqueue_for<J: WorthJob<Answer = Filing>>(
        &self,
        authority: JobAuthority,
        order: u64,
    ) -> Result<JobId, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        self.ask::<J>(&self.home.session(self.owner)?, authority, order)
    }

    /// `session`'s question to job `J` about `order`, on `authority`.
    pub fn ask<J: WorthJob<Answer = Filing>>(
        &self,
        session: &Session<Mart>,
        authority: JobAuthority,
        order: u64,
    ) -> Result<JobId, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        let options = JobOptions {
            authority,
            timeout: LEASE,
            max_attempts: 3,
        };
        let filed = session.try_act::<_, _, Error>(Run::fresh(self.owner, Synced {}), |d, _| {
            Ok(d.in_scope(SCOPE).insert(Due { order })?)
        })?;
        let due: EntityRef<Due> = filed.executed()?.0;
        let acted = session.try_act::<_, _, Error>(Run::fresh(due, Request {}), |d, _| {
            let asked = d.request_answer::<Filing>(due)?;
            self.jobs.dispatch::<J>(d, &asked, options)
        })?;
        Ok(acted.executed()?.0)
    }

    /// One worker serving syncs to `erp` and shipments to `ship`, and where
    /// each plugin's leases arrive.
    pub fn workers(
        &self,
        erp: &Plugin,
        ship: &Plugin,
    ) -> Test<(HomeWorker<'static, Mart>, Leases, Leases)> {
        let (syncs, synced) = mpsc::channel();
        let (ships, shipped) = mpsc::channel();
        let worker = worth_query_ops::HomeWorkerBuilder::new(&self.home);
        let worker = PluginHost::serve_jobs::<Mart, SyncOrder>(
            &self.jobs,
            erp.installed.plugin_id(),
            worker,
            {
                move |leased: LeasedJob<SyncOrder>| {
                    syncs.send(leased.lease).map_err(|_| Error::InvalidConfig)
                }
            },
        )?;
        let worker = PluginHost::serve_jobs::<Mart, ShipOrder>(
            &self.jobs,
            ship.installed.plugin_id(),
            worker,
            {
                move |leased: LeasedJob<ShipOrder>| {
                    ships.send(leased.lease).map_err(|_| Error::InvalidConfig)
                }
            },
        )?;
        Ok((worker.build()?, synced, shipped))
    }

    /// The plugin completes the attempt `lease` holds with `seq`.
    pub fn complete<J: WorthJob<Answer = Filing>>(
        &self,
        lease: &SignedJobLease,
        seq: u64,
    ) -> Result<JobAdmission, Error>
    where
        Mart: Declares<Effect, JobDispatch<J>>,
    {
        let token = self.jobs.verify(lease)?;
        self.jobs.complete::<J>(token, &seq)
    }

    /// The ERP plugin's webhook provider, verified under its own key.
    pub fn erp(
        &self,
        plugin: &Plugin,
    ) -> Result<WebhookMount<Mart, ErpEvents, HybridWebhookVerifier>, Error> {
        let verifier = HybridWebhookVerifier::new(plugin.key.verifying_key().clone());
        let config = WebhookConfig::new(verifier, plugin.installed.principal());
        let admission = WebhookAdmission::new(|d: &mut Draft<'_, Mart, Status>, e: &OrderSeq| {
            d.in_scope(SCOPE).insert(Order {
                order: e.order,
                seq: e.seq,
            })?;
            Ok(())
        });
        PluginHost::mount_webhook(
            &self.ingress,
            plugin.installed.plugin_id(),
            config,
            admission,
        )
    }

    /// Event `seq` of `order`, signed by `plugin` as delivery `id`.
    pub fn event(
        &self,
        plugin: &Plugin,
        id: &str,
        order: u64,
        seq: u64,
    ) -> Test<(HeaderMap, Vec<u8>)> {
        let body = worth_value::encode_column(&OrderSeq { order, seq })?.into_vec();
        let headers = worth_jobs::sign_webhook_request(&plugin.key, id, self.home.clock()?, &body)?;
        Ok((headers, body))
    }

    /// A workload token for `plugin`, asserted with its own key.
    pub fn token(
        &self,
        plugin: &Plugin,
        jti: u8,
    ) -> Result<worth_sso::WorkloadToken, worth_sso::Error> {
        let exp = Timestamp::from_unix_micros(self.home.clock()?.unix_micros() + 60_000_000);
        let assertion =
            plugin
                .key
                .client_assertion(plugin.installed.workload(), ENDPOINT, [jti; 16], exp)?;
        self.idp.workload_token(&assertion, ENDPOINT, None)
    }

    /// The orders `MAIN` holds, filed there or answered for one that is due,
    /// as the auditor reads them.
    pub fn orders(&self) -> Test<Vec<(u64, u64)>> {
        let session = self.home.session(self.auditor)?;
        let pinned = session.pin()?;
        let mut orders = Vec::new();
        for row in pinned
            .query_with(Orders, worth_query_host::QueryOptions::All)?
            .rows()
        {
            let row = row.decode()?;
            orders.push((row.order, row.seq));
        }
        for row in pinned
            .query_with(Filings, worth_query_host::QueryOptions::All)?
            .rows()
        {
            let filing = row.id()?;
            if let Some(Standing::Current { value, .. }) = pinned.standing(filing)? {
                let due = pinned.view(filing)?;
                orders.push((pinned.view(due)?.order, value));
            }
        }
        orders.sort_unstable();
        Ok(orders)
    }
}
