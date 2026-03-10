-- seed_tokens.sql
-- Populates the Rust DB tokens_token table from the Django production data.
--
-- Usage:
--   psql "$RUST_DATABASE_URL" -f scripts/seed_tokens.sql
--
-- This script is idempotent: ON CONFLICT DO UPDATE overwrites existing rows.

BEGIN;

-- Temporary staging table for COPY
CREATE TEMP TABLE _tokens_staging (
    address       BYTEA NOT NULL,
    name          TEXT NOT NULL DEFAULT '',
    symbol        TEXT NOT NULL DEFAULT '',
    decimals      INTEGER,
    logo          TEXT NOT NULL DEFAULT '',
    logo_uri      TEXT DEFAULT '',
    events_bugged BOOLEAN NOT NULL DEFAULT false,
    trusted       BOOLEAN NOT NULL DEFAULT false,
    spam          BOOLEAN NOT NULL DEFAULT false,
    copy_price    BYTEA
);

COPY _tokens_staging (address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price) FROM STDIN;
\\x0011d3a7203e8f56b6c2eb3ad60fd6e9d425c8b6	SDUCK	SDUCK	18			f	f	f	\N
\\x005851f943ee2957b1748957f26319e4f9edebc1	Silver	$AG	18			f	f	f	\N
\\x00b98312bcefd8c0fb472b4d8cf847d5c119e405	Sonke	SONKE	18			f	t	f	\N
\\x00cee859d4538e3fb4d2b60112a769abc163cf73	Jerric	JERRIC	18			f	f	f	\N
\\x00e316ca887ce38caa18eaa59f99576fc5d0c640	CANIC	CANIC	18			f	f	f	\N
\\x0105d0eaf9241e90590833ee9675423c6cfde9c4	Spinner	SO	18			f	f	f	\N
\\x011be941e8aa906f38ef04a0d387f9f598265b4d	REAPER	REAP	18			f	f	f	\N
\\x017b4ae0ddc12eec322afc429f495ba4028ac539	S Liquid Staking Token by Millennium Club	mS	18			f	f	f	\N
\\x01c571b55e9e98accc82230cd80b5c403b472295	Deez nuts	DEEZ	18			f	f	f	\N
\\x02537a1c5ba436199f3753898190b14f5c6de8d5	BUNNI	BUNNI	18			f	f	f	\N
\\x025a7c3d66fec0e2a7e7880f187f7bd96158abff	Spinner Test	TST	18			f	f	f	\N
\\x02cdd88a86e0e12e55b8bc5280959980c6000afb	CUCTUS	CUCTUS	18			f	f	f	\N
\\x02fe7971a8fe99b7ffe42eb53074718046855b3a	SENIC	SENIC	18			f	f	f	\N
\\x036753ab908f5734308d781ce50e5c93c8d12a84	Chicken	Chicken	18			f	f	f	\N
\\x039e2fb66102314ce7b64ce5ce3e5183bc94ad38	Wrapped Sonic	wS	18			f	t	f	\N
\\x03a05f8b223616e04c0743c627367beca8068b86	TOMBED	TOMBED	18			f	f	f	\N
\\x03a67d5d88248e24d4a5dd15bf80107fc908ca0c	coin liza agent	CLIZA	18			f	f	f	\N
\\x03a741b44239bbf60d29948c575b1eebe710b5d9	Daos coin	DAOS	18			f	f	f	\N
\\x03d3fb5668806bba775a5ee55ba5905149b0ce64	ONLY SONIC	OYLYSONIC	18			f	f	f	\N
\\x03ea9cbb45ad08f5e40b086e9e62db584ea69884	WE 	WE	18			f	f	f	\N
\\x042f0976efa2024c35f57e284ef8fc90023fa9c1	DiamondShell.finance	DSHELL	8			f	f	f	\N
\\x045505a333566709c39ffc0299245e1837580968	Ai on hand	AIHAND	18			f	f	f	\N
\\x048a516e82a9d26ad0ce2ff4f3e1ba7f2e072535	Grokster	GRK	18			f	f	f	\N
\\x051b94b2f176aea8b1058d3d4173bceec2a193bc	SuperSaiyanSonic	SSS	18			f	f	f	\N
\\x05225a6416edaeec7227027e86f7a47d18a06b91	aglaMerkl	aglaMerkl	6			f	f	f	\N
\\x05357be6a973da0a43b9ab82c90bcc8a3ef074b7	QUANT	QUANT	18			f	f	f	\N
\\x054751a729ee2031296699cd655f81cb390a6319	Static DEX Token	STATIC	18			f	f	f	\N
\\x05480bc20e3f973e64d07e56b0b8c0e1dd788424	PIXEL	PIXEL	18			f	f	f	\N
\\x0555e30da8f98308edb960aa94c0db47230d2b9c	Wrapped BTC	WBTC	8			f	f	f	\N
\\x057687bdd9bc7717cd202c5afce29b6dc88770d8	National Basketball Association	NBA	18			f	f	f	\N
\\x05e31a691405d06708a355c029599c12d5da8b28	FantomSonicInu	fSONIC	18			f	f	f	\N
\\x05f0c7ca7b90e3786603108d42ca8dfd28d72075	SwapX GEMS	GEMSx	18			f	f	f	\N
\\x068e9e009fda970fa953e1f6a43d982ca991f4ba	Whale	WHALE	18			f	t	f	\N
\\x0720eceee55b82967a2490c6b16d2f4a40e04089	UndeadFantomDegens	UFD	18			f	f	f	\N
\\x07803cc672adf17db5bab287f48e7ea140b14509	SUPER	SUPER	18			f	f	f	\N
\\x07fe600220712d758f785f40474ecbeb81943cd6	Polter ETH	pETH	18			f	f	f	\N
\\x0827110914f0312206c91f2bdbfb043e55452c00	Bad Lady	BAD	18			f	f	f	\N
\\x08417cdb7f52a5021bb4eb6e0deaf3f295c3f182	USDp	USDp	18			f	f	f	\N
\\x086e5c6834ee2ea227118f61112c0034081d79f6	just buy $1 worth of this coin	$1	18			f	f	f	\N
\\x08f78597ef3804275902ada22ca9dc12256aee8e	alfaca	alfaca	18			f	f	f	\N
\\x09755f82dcad7af68d76589e1a487b80977e3410	66BITS	66BITS	18			f	f	f	\N
\\x098b411cd4ef83a988887f417a3c0c058ee2bbd5	bingbong	BING	18			f	f	f	\N
\\x09a55caf21e3d0808d35de4ecca569c9738963f2	Sonic 	Best	18			f	f	f	\N
\\x0a54364631ea37813a63edb3bba1c46f8d8304b2	Sonic Donks	DONKS	18			f	f	f	\N
\\x0aa14b2552d6bc35eba8b14422ea221a3f677fbe	explore	EXPLORE	18			f	f	f	\N
\\x0afd1b2afcba667527765732b12294286b92ca7b	ROME	ROME	18			f	f	f	\N
\\x0b221ffc006dc23c36efa79e86df29bdc4988802	Brushers	BRUS	18			f	f	f	\N
\\x0b6a365404c57e0b5cb9645beb56d49dc25dbeaa	Jelly Bear	BEAR	18			f	f	f	\N
\\x0baae4f990bd3d3bb23b96690b26a19b393cc948	Wahmi rocket	Wrocket	18			f	f	f	\N
\\x0c349fffac6a4dd340409808565b02e9e45be3bc	TORO SONIC	TORO 	18			f	f	f	\N
\\x0c45d04321e415a4eacf6cbf247cd82951cbc401	APE	APE	18			f	f	f	\N
\\x0c4e186eae8acaa7f7de1315d5ad174be39ec987	Angles Staked Sonic	anS	18			f	f	f	\N
\\x0c4f26755ad06f30bd074234c8c8a1fdd24bfb87	cat verse	CATV	18			f	f	f	\N
\\x0c7067ab71fe62babe253c20106cb9f94a8f6269	Sonic Chao Island 	SCI	18			f	f	f	\N
\\x0c881dc42d9983f8bf87c79e0dd66acf39756381	REDDO SONIC	REDDO 	18			f	f	f	\N
\\x0d0abe6bdffedc95a27ef94b21c7331c975fdb73	POMPA	POMPA	18			f	f	f	\N
\\x0d0e7c58ac2a52cca1385e105a0a91652328afa4	DeFive LP Token	DEFIVE-LP	18			f	f	f	\N
\\x0d248d1011e09db7489a9af12048acd3cb18db68	BTC	Btc 	18			f	f	f	\N
\\x0d7f523185e1b3680503bbe681bd8fea13fbdac7	The OWL	OWL	18			f	f	f	\N
\\x0dfcfe9434973957a80bc9d356474ce3cf56e6c3	Overnads	OVER	18			f	f	f	\N
\\x0e0ce4d450c705f8a0b6dd9d5123e3df2787d16b	Wagmi	WAGMI	18			f	t	f	\N
\\x0e3b1c9be555ec9806f6eab9bd101487f53cf0c9	Grok	GROK	18			f	f	f	\N
\\x0e899da2ad0817ed850ce68f7f489688e4d42d9d	GHOG	GHOG	18			f	f	f	\N
\\x0f5798eb9052ee62dfd973cfec0ee2dc6d7fca56	SONIC FROG	SFROG	18			f	f	f	\N
\\x0fc382da13feb600e8bd10696edb7d3983ba157b	EGGMAN	EGGMAN	18			f	f	f	\N
\\x103d5c90495f7602f92836032a4a93d72070d095	Panda cion	PANDA	18			f	f	f	\N
\\x10b4147ea7e6af618f22a894161194209d76c3e9	Bonus NAVI	bnNAVI	18			f	f	f	\N
\\x119697496795ece0a2f6459708af570362cf8157	Claim your Sonic reward	sonic.kesug.com	18			f	f	f	\N
\\x11ada83cdd4771d280457beea4fd130f67f6ecc7	Color Blue	BLUE	18			f	f	f	\N
\\x1217bfe6c773eec6cc4a38b5dc45b92292b6e189	OpenUSDT	oUSDT	6			f	f	f	\N
\\x1227a37d3f91effbcd8282ee0b3ce249cdef09ff	OINK	OINK	18			f	f	f	\N
\\x12565f87366ef29e121c9ca8e77ef2520450aebc	SONIC	SONIC	9			f	f	f	\N
\\x125e7b3a715d2a8c5a8518301c7e4356ff54b7a0	Oni Coin	ONIC	18			f	f	f	\N
\\x12b6aca62892a8177b8640f047eec0466a8bb99b	PULSE	PULSE	18			f	f	f	\N
\\x1313499fcd9649e41f914b2d1adf8dc47a47b432	Sonic Fear Index	SFI6900	18			f	f	f	\N
\\x131f5ae1cbfefe8efbdf93da23fa4d39f14a817c	Froq	FROQ	18			f	t	f	\N
\\x132819400bba6f7c904e8fdd854ec08de5f1cd1e	Baby Sonic	bS	18			f	f	f	\N
\\x134c82ba00a7d6dc111199b081a377a5d4ba911a	Lend Sonic on Dahlia stS/S (94% LLTV)	ROY-DAH-1	24			f	f	f	\N
\\x1384fffaf78e963a3a1159b21fe16640dc2a8edb	DOGEMARS	DOGEMARS	8			f	f	f	\N
\\x139c0024c736349b48f66567381391de8b236c1f	Bucket Protocol	BUT	8			f	f	f	\N
\\x13eba2e785bc4a9671ca9c5fc1ec19f5f9f729ed	Claim your Sonic reward	sonic.kesug.com	18			f	f	f	\N
\\x13f2131b772d74a3c343a2bd09422f4cd969dcb0	Aquatic 	AQUA	18			f	f	f	\N
\\x155f37470a79ba62abae2ac1ec62d77218eb938a	Staked + Bonus NAVI	sbNAVI	18			f	f	f	\N
\\x159628f93c144c0a81f3900c749557d7d45f71ce	TheTickerIsFantom	Fantom	18			f	f	f	\N
\\x1606679b0a15cd0fb8ae91ea4ad2a69d3f101950	Fee + Staked NSLP	fsNSLP	18			f	f	f	\N
\\x168928b960e3a389be7d7ba5da4a78dac8e6528b	Aique ai	AIQUE	18			f	f	f	\N
\\x16a0bfc1c6e331788e0a5096911cdcd9943d2c9c	SDEAMON	sDeamon	18			f	f	f	\N
\\x16ad1eac2f82b0c7cb34a96f9ff182bc439955dd	ANON ON SONIC	ANON	18			f	f	f	\N
\\x16edf192a549c8c9ed89c209f55d71a744534fe0	GROK GANG SONIC	GGS	18			f	f	f	\N
\\x16ffe5b7b87c6cdb445813390feb9c585e1a8682	FAT	FAT	18			f	f	f	\N
\\x170eb0a66204feb483f9dd8c2c57f6fd8fc4dadc	Pegasus	PGS	18			f	f	f	\N
\\x17af1df44444ab9091622e4aa66db5bb34e51ad5	Tin Hat Cat	THC	18			f	t	f	\N
\\x18033204177b068bc3a39accf8e91c6f3ac26806	Keyboard Kitten	KEYKITTEN	18			f	f	f	\N
\\x186017412be91ceaeb3bbab6b45ef8df7cf5ee85	Botify	Btf	18			f	f	f	\N
\\x189d4c4f4f2e385db3ba2bc77afe7d9c47aeb314	Polaris	PLRS	18			f	f	f	\N
\\x18aff219890b474607071842f6981555667366a6	Onchain	ONCHAIN	18			f	f	f	\N
\\x18b2195bf659f69c954be505d0604a0ce2b9ed90	Claim your Sonic reward	sonic.kesug.com	18			f	f	f	\N
\\x194d7bc228d755fa2cb57014b030b9519e6c2a39	Mari	$MARI	18			f	f	f	\N
\\x196d13d000ea24593a64b1ebd5619aafb7295dad	OnlyX Social	Onlyx	18			f	f	f	\N
\\x1994355d537d135b28a27b761d2db3b871e7123a	Dividen_Tracker	Dividend_Tracker	18			f	f	f	\N
\\x19980b81272dbe83f5dbaa0717af645060401998	GandalfSigmaBidenDogeTeslaShrek1998HondaCivicBONK	Cryptocurrency	9			f	f	f	\N
\\x19bb9fae61ec74aee8a39dd74eb46e2a445c17a0	VooDoo	VODO	18			f	f	f	\N
\\x19f4d8b6bbaf4cfbc1b3162f6b069ff057a8f737	King Pizza	PIZZA	18			f	f	f	\N
\\x1a48c33d6675b855d138c527dbd5ca933a39cef8	Maga Kitty	Maga Kitty	18			f	f	f	\N
\\x1a4a4ee63cd1b9b2ec4023912216da4f9de50538	SONIC STONK	STONK	18			f	f	f	\N
\\x1a672e16ba5a12a9775ee108bc091f5129264728	Sonic the Hedgehog	Hedgehog	19			f	f	f	\N
\\x1a6f100d5d905b01336ab5d4a39030da6a38c7c4	prometheus	prometheus	18			f	f	f	\N
\\x1a75dea7478cbfb85d1a040bda5656d699bfd468	World’s Largest Spaces	Spaces	18			f	f	f	\N
\\x1ab563f0a5fc5c58f633ec3dbff1c3d9d84fc5e4	SonicSwap	SonicSwap	18			f	f	f	\N
\\x1accebb371e450cf54202b946bea8cf8b7e19f79	9-Way Mirror Money	9WMM	18			f	f	f	\N
\\x1c664fbdc2f881ce8c947691f523b5995cb3df3d	Swastiika	卐	18			f	f	f	\N
\\x1c857d6e283ad4ae6a35833c6386b51184a08db2	WE Sonic	WE S	18			f	f	f	\N
\\x1cc5526a58290dc0363f5267c9e5dd5836f851ba	Anggela 	Agl	18			f	f	f	\N
\\x1ce47649ebacddf6ce3526a9cd54c5c3e05b39d5	Keyboard Dog	KEYDOG	18			f	f	f	\N
\\x1cebc031700f23df70e725fb8c57ea8afba7dbb2	Beefy's Moozical No. 1	bpt-50beS-50BeefyUSDC.e	18			f	f	f	\N
\\x1cf2f7f8a48e39726a0dea283563c0b78af764e3	Just a JeetGuy	JEETGUY	18			f	f	f	\N
\\x1d4c30bfaffe6abff815a68897c268ae04e86bbb	SKIMASKCAT	SKIMASKCAT	18			f	f	f	\N
\\x1d97e1655defe6411950f68dc96ebfd337a72dd5	DebtFree	DebtFree	18			f	f	f	\N
\\x1de27c51ae6ee4a536814214880a0f554f1ef124	Dr fuckin	DRFUCK	18			f	f	f	\N
\\x1e333f48e88a716a8b74af29e9f703598d8142d1	Freeze	FREEZE	18			f	f	f	\N
\\x1ecfa7a6434159217aeb4f1594830ea7f9cb8d40	Treasure Keep	TK	18			f	f	f	\N
\\x1ed0868ac717a0ea1c926076aa79c8217c5b6bcb	Al	PAN	18			f	f	f	\N
\\x1ef724fbdf62da426321c35f66e8f097ece5851a	GOAT	GOAT	18			f	f	f	\N
\\x1f567c78447c65ae1c2e1f89f08e28e393d6c682	Sonic cat	CAT	18			f	f	f	\N
\\x1f68e02f9b5ea9222cc62fd10ce5aa0c4053e071	BASED TURBO	TURBO	18			f	f	f	\N
\\x1fa898afe5ea534a1fd50cb785ef4c27cf255106	the simsons	simsons	18			f	f	f	\N
\\x1fadae0e6d68143bacd3b6da3a57d4e3adc724a7	Tako	Tako	18			f	f	f	\N
\\x205b17375986712130c9d6b73d63afaef832da6d	Tala Hess - The Monster Meme	tala	18			f	f	f	\N
\\x2063805ad4ab8ca828c22527249054c493855dab	Mc Donald's	MCD	18			f	f	f	\N
\\x22ab0f58d80f7bfec1d3cf0beeba54e6bbef8442	Andrelio	ANDR	18			f	f	f	\N
\\x22adc6fe7e246466151d84ea2660467c6cc61257	Spider lily	SPIDERL	18			f	f	f	\N
\\x22dee552f266a9485a78635ece4dddee7afb4e5b	Sonic Game	SGAME	18			f	f	f	\N
\\x230e36e8370b7574665443bbdccf0ce429632456	PENIS TOKEN	PENIS	18			f	f	f	\N
\\x2321fb6fb74a773093288014eb7cc35319b4e6b1	Ble	bO	18			f	f	f	\N
\\x2378db65511aa9c043a465d891cae57aa8c767f6	Snoop Bat	SNOOPBAT	18			f	f	f	\N
\\x23cecb1202f535def68e948bdded0c65a867a735	KING S	KING S	18			f	f	f	\N
\\x2410f6b9e0a049e37095e5c73bae88056866e3d9	Skate Girl	GIRLBOARD	18			f	f	f	\N
\\x242e36d5f6ec928f59c6c84c75650df78240d473	Mickey 	Mouse 	18			f	f	f	\N
\\x2453070a3083f978bd32a503f5eba83eca4d757d	Nigga Statue	STATUE	18			f	f	f	\N
\\x2457cf264712b05586c905e8c26413e0876e8a0b	Launcher010	LTK010	18			f	f	f	\N
\\x247514be96a1d44f096e4021e4a3055e833d3700	dexBooster	BOOST	18			f	f	f	\N
\\x248b3d55a18be638c4cd3063dc68bd9f6e5da441	Book Of Sonic	BOOS	18			f	f	f	\N
\\x2492ef23dc6ea3df3946b9c2f86ba41ca41b7b03	Ai Bot	AIBOT	18			f	f	f	\N
\\x24b50d4bf6c9f2dc87a2a696c13cb7daaed92d45	Haunted ICE	ICE	18			f	f	f	\N
\\x25ab18c5d94490d8b58e002341da84c5125bb2dd	JANE	JANE	18			f	f	f	\N
\\x25b0a02c8050943483ae5d68165ebcb47eb01148	Vicuna Gem Fragments - Season 1	VicunaFragmentsS1	18			f	f	f	\N
\\x25b2155126775304e50b1841c9a464f34f325c55	SAROS AI	SAROS	18			f	f	f	\N
\\x26206eee84ee07a0982a760d2b9e1cc39fe8c692	Sonic Quack	SQUACK	18			f	f	f	\N
\\x26230dc91e66b73868ccb0f62f85cf75bfaecff5	Andre da Derp	ANDERP	18			f	f	f	\N
\\x265494a49120308b27cbc68874d1376754cc4ffb	Thunder	THNDR	18			f	f	f	\N
\\x270448b8e9da7646a0f59f5e337e7de566b34fc3	PEPPER	PEPPER	18			f	f	f	\N
\\x2745d7a9c75fc3a8fd8f02e72efe9098427b6eef	WE	WE	18			f	f	f	\N
\\x283de1ad81040c01cb5174f8f5b0055f1a7acf42	GM SONIC	GM	18			f	f	f	\N
\\x284d81e48fbc782aa9186a03a226690aea5cbe0e	Atoll ETH	atETH	18			f	t	f	\N
\\x286e3e909595ce5bc9b740aa99bbc469c96b18e6	HAMSTER	HAMSTER	18			f	f	f	\N
\\x29127e3d7f02b0c34538fc1ed60ec643bc64d77b	JAMBO	JAMBO	18			f	f	f	\N
\\x29157ce8ca1b60a13ea9053d2ccdcf239fecb15d	Omega	OMEGA	18			f	f	f	\N
\\x29219dd400f2bf60e5a23d13be72b486d4038894	Bridged USDC (Sonic Labs)	USDC.e	6			f	t	f	\N
\\x29b0480aaed3a90828843a5abcfbbf556655bb12	DeFive	FIVE	18			f	f	f	\N
\\x29b32161af1bb5b178719f5d6a3b225d15db8511	HORNY	HORNY	18			f	f	f	\N
\\x29ba234e96df7e8430bd6eb0d23c7e63a75ece7e	Jolay	Jly	18			f	f	f	\N
\\x2a10da6a946401536a5af9a968e928ede8d35c27	jarjit sigh	JARJIT	18			f	f	f	\N
\\x2a9fe0f79b42f73c03b3146c8c4c6f7f04e7ddae	Vested NLP	vNLP	18			f	f	f	\N
\\x2abacdd4285418f64e4b5dc711927c0ab6d0276b	Flash Bot	Flash Bot	18			f	f	f	\N
\\x2ac457d7f225ac6e89edb6ac2cb21293d77ddfc9	Yehrold	YEH	18			f	f	f	\N
\\x2ae9b24707a3f266cad1c1a0348f7028c80b9090	Prometheus Pantheon	PROMETHEUS	18			f	f	f	\N
\\x2b5754497658bfa22945a060ee2496c8777d1c0e	shwd	shwd	18			f	f	f	\N
\\x2bbdb617ae370af1c57db9366d837ac249335c85	Clown chicken	CCHICK	18			f	f	f	\N
\\x2bc66c5c1a2ec05c477e56c1fdb5d9d2aed339e5	Alone	ALONE	18			f	f	f	\N
\\x2be17859e8042b4deb1e9ea08cf15858eb4bd80a	SONIC RACKS	RACKS	18			f	f	f	\N
\\x2c53d96acf20b4ed9aff20cd82971e06d53b0bd7	Snow Bank	SNOWBANK	18			f	f	f	\N
\\x2c6522a8d424bf965adeb5607f8f77774926f355	SONIC WORLD	SWORLD	18			f	f	f	\N
\\x2c992cfa4bbc78c5287234db3b5754e314cf0ba4	Pika White	WPIKA	18			f	f	f	\N
\\x2cdf7ea11aeb82869c6541e838012b74d899726c	DARKHOLE	DARK	18			f	f	f	\N
\\x2d0e0814e62d80056181f5cd932274405966e4f0	Beets	BEETS	18			f	f	f	\N
\\x2d10a2e2d680564a942e98ee43e35553db990807	Sonic Tequila	STeqila	18			f	f	f	\N
\\x2d11ade5f1037356b9aa2dff23ba9dc64c120e5c	ANEWDAY	ANEW	18			f	f	f	\N
\\x2d1909caf1acb9056bc833191b855cb7abdde490	mushroom	MUSHR	18			f	f	f	\N
\\x2e1dd5b2b45d243b7d2067d802e0bff4eedef7ab	LISA	LISA	18			f	f	f	\N
\\x2e23f756e4e0a5c62cf1e5d7e03b1707089f5508	Mountai Britanicca	MOUNTAIN	18			f	f	f	\N
\\x2e85b46c95fbfc2d4138616480ed96762e446f11	Sherex	SHRX	8			f	f	f	\N
\\x2e95b0cf995e6d323f1a5a74ee19739222b23875	Baby Cat	BABYCAT	18			f	f	f	\N
\\x2eb8f8bbb1ba1735a6b58d8bfac40bf9cc634c57	The Blacky Cat	BLACKY	18			f	f	f	\N
\\x2ed5c2cdca640219dcdf548a560e62faa0adbcc8	PYTHON	PYTHON	18			f	f	f	\N
\\x2efd87e7e38160cef2c49871505628196c6b1f44	Andrott Weiler	ANDROTT	18			f	f	f	\N
\\x2f87bf2bb57b854aabb76dd3b6ee294832271238	BOTIFY AI	BOTIFY	18			f	f	f	\N
\\x303f986774aec954fb4b62146825aeec745dd780	WIBE CAT	WCAT	18			f	f	f	\N
\\x309c92261178fa0cf748a855e90ae73fdb79ebc7	Wrapped Ether on Sonic	WETH	18			f	f	f	\N
\\x30b9fbf3d78bd94d221d8ba110b811c886e6b197	MEMDEX	MEMDEX100	18			f	f	f	\N
\\x30c8cf6b46aa4df3f9fbc2857aca92f10a6cad7f	Eliteness.Network	ELITE	18			f	f	f	\N
\\x3125063b1d6a97ecdcde9ce9a6cd8e5c178e496e	Btc In Future	BTCFUTURE	18			f	f	f	\N
\\x314212a949db03b0c4410ebe20c6f89bc0f93f75	Clanker Lisa	CLISA	18			f	f	f	\N
\\x31c0feb7494ea381aa0d309eb71c90937e31f055	AGEN HUB AI	AGENTHUB	18			f	f	f	\N
\\x31cc6010e03367a8e2e911cff4d78eb308db917d	Snakemoon	SNAKEMOON	8			f	f	f	\N
\\x31e2eed04a62b232da964a097d8c171584e3c3bd	OIL	OIL	18			f	f	f	\N
\\x321bfff11014c8c5be67f35a144b24c429b7b8e6	GenesisAI	GenesisAI	18			f	f	f	\N
\\x322c392ef20215000564772d868b1a1764e4f2aa	blub	Blub	18			f	f	f	\N
\\x322e1d5384aa4ed66aeca770b95686271de61dc3	Silo Finance Borrowable USDC.e Deposit, SiloId: 20	bUSDC.e-20	6			f	f	f	\N
\\x32945ed3ad16e7bd7716b17a22e056c42fb35fbb	Rocky Memooa	RMM	18			f	f	f	\N
\\x3306da7a435237131c377a4f27c695fec56d6343	Sonic Bull	sBULL	18			f	f	f	\N
\\x33129aa84f969845c0cca50e4161767a246b2ea1	FANTOM	FTM	18			f	f	f	\N
\\x3333111a391cc08fa51353e9195526a70b333333	Shadow Liquid Staking Token	x33	18			f	f	f	\N
\\x3333b97138d4b086720b5ae8a7844b1345a33333	Shadow	SHADOW	18			f	f	f	\N
\\x3368968104f1b089e40a8e10bd04b547750ed034	blur	BLUR	18			f	f	f	\N
\\x3386e72c227fc16a6d653994d275db46e43bed56	Sonigga	Sonigga	18			f	f	f	\N
\\x33b34d3a6dc5bfee722c7f8c6c35d9703788bf66	Tiny Mouse	TINYMOUSE	18			f	f	f	\N
\\x3419966bc74fa8f951108d15b053bed233974d3d	Beets Gem Fragments - Season 1	BeetsFragmentsS1	18			f	f	f	\N
\\x342781fd3d3f73bdb54b2dedd925f2ad81b48590	SonicPooh	SPOOH	18			f	f	f	\N
\\x3445c7fbcfa037b004fa3752382019afd502b3f2	Jasstin 	Jstin	18			f	f	f	\N
\\x350708fe3396e066ffc981fbd560dc34905ca98d	Quoll SWPx	qSWPx	18			f	f	f	\N
\\x36118ae70ecbd71ac0192fbdf78e838566822ae7	PINKO	PINKO	18			f	f	f	\N
\\x36cbd0eee0f405ba2eab809f316a443509dcc8fb	Binary world	BINARY	18			f	f	f	\N
\\x36feb582c4e43783763151bb5dfcebc72cf77c64	OneDollar	OneDollar	18			f	f	f	\N
\\x3743382b65ca215c8ce314b46be8eb5a8f6451fb	MASTER MATH	MATH	18			f	f	f	\N
\\x377175c33b3495ff7c0d26d41db45cf40de49cde	KNUCKLES	KNUCKLES	18			f	t	f	\N
\\x37a151323cea52125a32539362cc7a3df514ad58	Harambe on Sonic	HARAMBE	18			f	f	f	\N
\\x37cd2af19c3a26d0f8c5f1d15714434d395c55d6	Sonic bear	BEAR	18			f	f	f	\N
\\x37d026e511134c3d19b73096d773fc7a31079cc5	SonicSuperFly	ZUPA	18			f	f	f	\N
\\x3854fd4712eb3a5aa51c949c29cace84f7ed2efc	Shilly	Shilly	18			f	f	f	\N
\\x38628cb4cc74cbdfb6ddd877b17c1f60fcae7c2c	BLACKHOLE	BOL	18			f	f	f	\N
\\x38632cae24b3df7ecbe0e7049d7ab3a7617b5756	Pit bul	Bul	18			f	f	f	\N
\\x387c3a994c715f19050e0e133c97e923b8ba172c	Sonic Kitty	SKITTY	18			f	f	f	\N
\\x3934047e1a2e68ce920bd060b50a7bee3398a996	SONIC MONKEY	SMONKEY	18			f	f	f	\N
\\x39838b880ba948c49aab7253f61ce1e00c30c014	FUCKMULTI	fMULTI	18			f	f	f	\N
\\x39926617c46dce1cbc0c284e33dc1a2b6726c990	view	VIEW	18			f	f	f	\N
\\x3a09f53bc84ed43a500c09ea838695dbf5480c09	Nigger P	NIGP	9			f	f	f	\N
\\x3a205d6b241238cd287643f10a40a7682a99387e	Baby	Pinguin 	18			f	f	f	\N
\\x3a516e01f82c1e18916ed69a81dd498ef64bb157	SNAKE	SNAKE	18			f	f	f	\N
\\x3a529001b49360bf48c4ad506aa85eb07e63135a	STONKS	STONKS	18			f	f	f	\N
\\x3a86b045561265f8e88c7cec010a701a719d5c00	The Black Sonic	BLACK	18			f	f	f	\N
\\x3aa08287b6845d553681a8d059a2d31c9cd96fb9	Dino	Dino	18			f	f	f	\N
\\x3ad2234ebfed9deefab94b9719aebc07f8510d47	DADDY EGGMAN by YOKO by Yoko	daddy_AI	18			f	f	f	\N
\\x3b0cffda9a5ab64135c227638e777ceec0c243a8	Fang Dao	fDAO	18			f	f	f	\N
\\x3b2ce558eec07099e668e4cf1c5b47aad2968785	MLH Token	MLH	18			f	f	f	\N
\\x3b58a3186f1801cd535c4aa656f3b75b0cd84264	ASSASIN	ASSASIN	18			f	f	f	\N
\\x3ba5eb0018d80d6688cae95e0e7e1e1c9035ca09	Ayo4	Ayo4	18			f	f	f	\N
\\x3baae999445f2fe627838dc4f2eb1dbd8f29f7d0	FARTMOMMY	FARTMOMMY	18			f	f	f	\N
\\x3bce5cb273f0f148010bbea2470e7b5df84c7812	Sonic ETH	scETH	18			f	f	f	\N
\\x3bd05b7e2f53bd046b40bf4b547389a419f2e0ee	Stake DAO USDp/frxUSD Vault	sd-USDpfrxUSD-vault	18			f	f	f	\N
\\x3bed0daf59a0a6fc8d2aefff015600641c4ed952	Sonic Market Gem	SGEM	18			f	f	f	\N
\\x3c1454dd7ad52b4faa40a0bf3a28d98897fc036e	FOXY	FOXY	18			f	f	f	\N
\\x3c2c70b5d037ac6043ea7e6a9c62af685af1f1e8	SwapX GEMS	GEMSx	18			f	f	f	\N
\\x3c334b0af5dc185db335677b49808b734ea3ae6e	Shadow the Hedgehog	HEDGEHOG	18			f	f	f	\N
\\x3c574d2cf46379cb8dce3b152673a4f69ffef160	THRESH	THR	18			f	f	f	\N
\\x3cf934f9176870d724143291387549caa76f3142	The Shimpson	SHIMPSON	18			f	f	f	\N
\\x3e43aa6281c8341b06f502c4f204d3242f67599f	Polter USDC.e	pUSDC.e	6			f	f	f	\N
\\x3e5250a70efa751a1644a1661f4df2998c517568	H3RMES Finance	H3RMES	18			f	f	f	\N
\\x3e5ae3ba27db5330f6bad0c521e8070b83511ff0	Borko Maximus	Borko 	18			f	f	f	\N
\\x3ea31d9c7808a308de0de7f371c91200bcd1bb62	NEWTON ON SONIC	NEWS	18			f	f	f	\N
\\x3ec3849c33291a9ef4c5db86de593eb4a37fde45	Staked Frax Ether	sfrxETH	18			f	f	f	\N
\\x3ed24e9d92bb959111fc4ec8aeaae87ee4823c8a	Magic Internet Money	MIM	18			f	f	f	\N
\\x3f3fd2cd59529c3b25fc455df88c4fbd461443ac	Summit Capital	SMMT	18			f	f	f	\N
\\x3f5ea53d1160177445b1898afbb16da111182418	Pendle Market	PENDLE-LPT	18			f	f	f	\N
\\x404ddd4d8b056b80015037845d8a328fee70e589	i got ya mfer	MFER	18			f	f	f	\N
\\x405013a2119331b4163de359e537df21c6e8dc4c	Pan 	Da	18			f	f	f	\N
\\x406d1d10a7b26d16a707975ae2bf0f889731a331	Shark Coin	SHARK	18			f	f	f	\N
\\x40933500d88760b8b5e6ee5910c2dda7ee8041d0	Fee NAVI	fNAVI	18			f	f	f	\N
\\x40dad2333385dba0a34cfd039387ad8c67088e16	TENTAQUIL	TENTAQUIL	18			f	f	f	\N
\\x40f1b44a67716e367503ea2592942edcc5756fdc	Pepe Punks	PP	18			f	f	f	\N
\\x40f77f1a028fb5bc60a78e4df4b7614cf60d22dd	TESTI	TESTTT	18			f	f	f	\N
\\x41211648c51acb9a5f39a93c657e894a0bdb88e4	Tails on Sonic	TAILS	18			f	f	f	\N
\\x418a96e18471f7e510ba04b7f0476606854de676	Pinguin 	Ping	18			f	f	f	\N
\\x41b75cfb39a3bfe01dcaf9b39fcaa6d426c1639e	Unitree AI Robot Dog	UNITREEDOG	8			f	f	f	\N
\\x4206393ff4ff52cc42acc0165133799bf746ebaf	Sonic Team	STEAM	18			f	f	f	\N
\\x4227c901ca6af2afb772db7e93bb9ab25dd8adc5	Polter USDT	pUSDT	6			f	f	f	\N
\\x4277668e043f5b29a11785af6092f20cfc45a6a5	The Doge Father	TDF	18			f	f	f	\N
\\x429b90e251eb9fb0ed316182d8b2e4c9e95a195b	TOM	TOM	18			f	f	f	\N
\\x43edd7f3831b08fe70b7555ddd373c8bf65a9050	Frax Ether	frxETH	18			f	f	f	\N
\\x43f9a13675e352154f745d6402e853fecc388aa5	Sonic Goat	sGOAT	18			f	f	f	\N
\\x446649f0727621bdbb76644b1910be2163b62a11	Sonic	Sonic	18			f	f	f	\N
\\x44bd4f79a95cf04505f2dc5c8e2e4043f67c7b07	Polter.Finance Protocol Token	POLTER	18			f	f	f	\N
\\x44e23b1f3f4511b3a7e81077fd9f2858df1b7579	Millennium Club	MCLB	18			f	f	f	\N
\\x44f615c8fe57b91a53c35d4a5b36840dae81f6a8	Betti	Bti	18			f	f	f	\N
\\x44f88d999ceb8c1a05aa49678e23c94c4675875c	Book Of Sonic	BOOS	18			f	f	f	\N
\\x455d5f11fea33a8fa9d3e285930b478b6bf85265	Staked Sonic ETH	stkscETH	18			f	f	f	\N
\\x45b76710f66734eda446484db5623572251dd79e	KROKO	KROKO	18			f	f	f	\N
\\x45cab2626496e3d82f68268d23dc85cb6412a89f	Rome Finance	RF	18			f	f	f	\N
\\x45df2da89b11c8500a99e8b23f078b1d2db75681	Ble	bO	18			f	f	f	\N
\\x4624f123fa358dfd3baae3ecbce49e82efbca445	PINKMAN SONIC	PINKMAN	18			f	f	f	\N
\\x4630a4e6efa95566ea008ed1c45fb0887148dee7	KashOnSonic	KASH	18			f	f	f	\N
\\x463944c5795e91f0fecf90a78f44dcff4bc250bd	Cyber Sonic USDT	SUSD.c	18			f	f	f	\N
\\x4650e71b1f944e931f20c5d637e65878a24c96ae	Panda bamboo	PANDA	18			f	f	f	\N
\\x469c2c1f93d5ef8bdbcb3967eb3e63696c1aa279	CYBERDOG AI	DOGEAI	18			f	f	f	\N
\\x4736390bbdc7897122cdaf9158a4cc385b84f0fd	EROR COIN	EROR	18			f	f	f	\N
\\x474135517af2bde1de0930f688a189399da628e6	Super Meow	MEOW	18			f	f	f	\N
\\x47a3d597f07284a1899b17d5a5912fb759f30522	phantom	PHANTOM	18			f	f	f	\N
\\x47a80e44124c3695b9bd7dbc7392511559768a8e	beauty	BEAUTY	18			f	f	f	\N
\\x47d8490be37adc7af053322d6d779153689e13c1	Silo Finance Borrowable wS Deposit, SiloId: 3	bwS-3	21			f	f	f	\N
\\x486b6fa0419b33a0c7a6e4698c231d7e2f2d5299	Moon Bay	MOON	18			f	f	f	\N
\\x489e0a78fcb4841729c00638ed9ce306973a88fe	NAVI LP	NLP	18			f	f	f	\N
\\x4930be803bfb0faca970b64a031e09956e6f0140	Tiny Whisker	TIINY	18			f	f	f	\N
\\x495d3a3a954185b876a63b023f13b7f4b0ce35d2	Sonic X	SonicX	18			f	f	f	\N
\\x4a462cc2578b8bd7b8f385f887e443edbcc806cd	bula	BULA	18			f	f	f	\N
\\x4a6a7d00d48c1bf8b383433975fc5d25813c90b7	Sonic Shadow	SS	18			f	f	f	\N
\\x4a7fd9a715fdbbd33555defe63bef47c8d937411	SPACE SONIC	SSONIC	18			f	f	f	\N
\\x4abb5c7e869a4a147c1fa7980942efeb40f9a4d4	FomoCoin	Fomo	18			f	f	f	\N
\\x4af3aa27b8652884710a94fe21a7499da44729f2	MangoJuul	MJUUL	18			f	f	f	\N
\\x4b4a3e97cfd95d493b4c6f59ea432b984c4550ef	Magic Sonic Coin	MSC	18			f	f	f	\N
\\x4b65bece1b64cb3bb9db6f264c3112fe06f90f40	Dragon Frog	DFROG	18			f	f	f	\N
\\x4b7ea91835b16995887463d4c7d110a6c5f1a5cf	BABY KITTEN	BABYKEY	18			f	f	f	\N
\\x4b8360b0becaaee27a3fe4b721810556aee1d4ec	The front of armament	T.F.O.A	18			f	f	f	\N
\\x4bba0693aa204c80229469d0c95034baeed57cda	OneRing	RING	18			f	f	f	\N
\\x4bc7c8097729aff5842311ea581eb33b4e7601f2	ELLIOT	ELLIOT	18			f	f	f	\N
\\x4c6ca45276ca55eeb5a748b762fa2bb99bdab9a0	Poppy	Pop	18			f	f	f	\N
\\x4cb8dcbd0e0daf4c7e028eb0953e795234b82b0c	SuperSonic	SS	18			f	f	f	\N
\\x4cc54a0d5f34fc32b8a5346126bf6b8e2a42286f	PENGUINS	PENGUINS	18			f	f	f	\N
\\x4cda47c931abb1fb8d7a5833efe86b5ddb8520af	The Sprout	FLEX	18			f	f	f	\N
\\x4d1eb37af3101d0be07b1a88aa077f802a65a81c	GARIC	GARIC	18			f	f	f	\N
\\x4d70d6541ee6ec3dd4849aee7ee584ee6c938bd7	Pixel Tard	PXTARD	18			f	f	f	\N
\\x4d85ba8c3918359c78ed09581e5bc7578ba932ba	Staked Sonic USD	stkscUSD	6			f	f	f	\N
\\x4d88251f9e3ffa4dd1cde495b4df12f92bd7068b	FAI	fai	18			f	f	f	\N
\\x4e216c15697c1392fe59e1014b009505e05810df	Silo Finance Borrowable USDC.e Deposit, SiloId: 8	bUSDC.e-8	9			f	f	f	\N
\\x4e2e5742e0a641787835629054577d7c5df47dc1	DevilSpooky	DBOO	18			f	f	f	\N
\\x4ec4e6e737116ec9d11d565fd56d1d711697174c	LOVE WAGMI	LOVE	18			f	f	f	\N
\\x4ec7ad80d665acc2624cd3cb4c79eea56c545fdc	FLASH	FLASH	18			f	f	f	\N
\\x4eec869d847a6d13b0f6d1733c5dec0d1e741b4f	Indi	INDI	18			f	t	f	\N
\\x4eff7700336e8a8bc143289fb04647c7ec076e48	Goose Town	Goose	18			f	f	f	\N
\\x4f078875980e271265e6ce9b8e43a448bbd51140	FUCKLES	FUCKLE	18			f	f	f	\N
\\x4f5b20857dcc6b2339dac0e5f2608d3441585029	Drb trump	DRB	18			f	f	f	\N
\\x4f92b0f508fc6d810102481a6bfbcf074db7e1ce	Sonic cat	CAT	18			f	f	f	\N
\\x4fa0e99431d894b5ce2d7a076babde1c26fdb248	CHADONIC	CHADO	18			f	f	f	\N
\\x5013a00750351e2004b6612ec40e80b1d12d1949	Sonic Meme	SM	18			f	f	f	\N
\\x504be443f354d4861f9f882ca34693640b2b0cc5	WEB3	WEB3	18			f	f	f	\N
\\x5050bc082ff4a74fb6b0b04385defddb114b2424	xShadow	xSHADOW	18			f	f	f	\N
\\x50bc6e1dff8039a4b967c1bf507ba5ea13fa18b6	sDOG	sDOG	18			f	t	f	\N
\\x50c42deacd8fc9773493ed674b675be577f2634b	Wrapped Ether on Sonic	WETH	\N			f	t	f	\N
\\x50efc3a7a952c18461db86d8c406adcd919dd5e7	newcar	NEWCAR	18			f	f	f	\N
\\x50ff1de1acf3345149d2773df6c4e9f8e6a43acf	Baby Broccoli	BBROCCOLI	8			f	f	f	\N
\\x511cda42b54e819b09225085d3fc8811292e371c	Blaze The Cat	BLAZE	18			f	f	f	\N
\\x5142608d2516a2caab7b6f4ec2b8a4655edeb67f	Popy	Ppy	18			f	f	f	\N
\\x51802baf3784c1f64abbfa0d32c7e38557814a90	PANDA30	PANDA30	18			f	f	f	\N
\\x51ab8b1a98d883f01a108451f4b92e9d2ec4474b	JOB	$JOB	18			f	f	f	\N
\\x51ce509832186fdf25c618463f7c70ab759fd77c	ARNOLD	ARNOLD	18			f	f	f	\N
\\x52946ef74d129a167ad91fa2132898a784c41206	Sincain 	San	18			f	f	f	\N
\\x52d577d543448fc5a9726be70d001f6b9f584c30	Lion Meme	LIONMEME	18			f	f	f	\N
\\x52e34b0897ec203930d1a2c56589c83c741da8be	Alien Ai	ALIEN	18			f	f	f	\N
\\x53f753e4b17f4075d6fa2c6909033d224b81e698	Silo Governance Token	Silo	18			f	f	f	\N
\\x541fd749419ca806a8bc7da8ac23d346f2df8b77	Solv BTC	SolvBTC	18			f	t	f	\N
\\x54361d527c2c28148e18f107f52f099f247b6d3e	MCLJeet	MCLJ	18			f	f	f	\N
\\x5438b622816d675657d7a6a6886b222cef352640	Ayo3	Ayo3	18			f	f	f	\N
\\x54a44d23b9fb13fb06ff53b98489b05af3515e2a	Urban Flow	$UAF	18			f	f	f	\N
\\x54affe20a05ad3fbd40e50c3640d5f593fdfbe6d	Renaissance Protocol Shares	RENAISSANCE	18			f	f	f	\N
\\x54b471c10aa7136fd5e45276fc9951ee0c44aea0	Thugs Life Cat	THUGS	18			f	f	f	\N
\\x54e1a2c2351cf52a4371f0cceadd17fcbf12dcf8	PINKMAN	PINKMAN	18			f	f	f	\N
\\x54f219469f8d6b938bd2d86d2b0256ed4cc3f8da	CINOS	C	18			f	f	f	\N
\\x55476f5a09f3170aa9dac179f65825cffe4cad81	Popcat	Popcat	18			f	f	f	\N
\\x5555b2733602ded58d47b8d3d989e631cbee5555	Shadow Wrapped Gems	GEMS	18			f	f	f	\N
\\x555a32c030dee1400b779561815b707caa3dcf1a	MuskCat	MSK	18			f	f	f	\N
\\x555b97e84c9ca4904520ca4ba9df44302cd8b80d	Blue Hedgehog	IRLsonic	18			f	f	f	\N
\\x55af69c9a789b2b48f5532cf0c296541cc487a8d	colour coin	COLOUR	18			f	f	f	\N
\\x55b51e14f9aee59c8d1248cd908f2524a97c8dac	Bag Protec	PROTEC	18			f	f	f	\N
\\x55f2cc49412a761d4d81ec6b47cf56f1d6a5fe95	FLASH	FLASH	18			f	f	f	\N
\\x56192e94434c4fd3278b4fa53039293fb00de3db	ThankYouSonicGod	TYSG	18			f	f	f	\N
\\x5678f98b90ab5efb0b8d62527d627226135a5a9c	BARRON	BARRON	18			f	f	f	\N
\\x56c8259562b706f2cad32aa55a8ae5ddc8aa09b9	Sad Boy	SADBOY	18			f	f	f	\N
\\x571a7ba014ff988279b6f5e6246760ac775170e6	SOCIAL 	SOCIAL 	18			f	f	f	\N
\\x57223d89fe4c8c52023d06e7d30ad10cc441f84e	Audit	AUDIT	18			f	f	f	\N
\\x572c2100b7d77c2fa01d9b8ce156e7652742de37	Vampire	VAMP	18			f	f	f	\N
\\x5733034e480fb6dc0e75619041dc5381362969e3	PEAR	PEAR	18			f	f	f	\N
\\x5787fb7bda29b1ea532b2aa2c69b990c915826d7	Sonic Panda	SPANDA	18			f	f	f	\N
\\x578ee1ca3a8e1b54554da1bf7c583506c4cd11c6	Aave Sonic USDC	aSonUSDC	6			f	f	f	\N
\\x58947c8b1259a12bb4deeb17845494b25c8e274b	Doge Dominion	DOGX	18			f	f	f	\N
\\x589b6d871a3636e86b2c2a075d9445b7ff78d8a7	FLASH COIN	COIN	18			f	f	f	\N
\\x59269267b7e3faf74dbd08718952195eeb1039b3	Amy Rose	ROSE	18			f	f	f	\N
\\x594e8e7828f5b77f44cad158ff326c990980f450	gems	gems	18			f	f	f	\N
\\x59524d5667b299c0813ba3c99a11c038a3908fbc	Yoko	YOKO	18			f	t	f	\N
\\x5959176ba6c7d309b497df654e2368960b3a7493	Mouse	Cat	18			f	f	f	\N
\\x59f6f8b1b42b221acfbd91230355676809eb4b73	88AI	88AI	18			f	f	f	\N
\\x59f85edcf71a3d880233f342e3fa0131f3830bde	Broccoli	BROCCOLI	18			f	f	f	\N
\\x5a5fa0ba6258537994a0a88b02980c4bb1722e5c	STONERCOIN	STONEY	18			f	f	f	\N
\\x5acb3e814907efaa5ae329eca5c86856b1a181fb	Wolf Coin	WOLF	18			f	f	f	\N
\\x5af79133999f7908953e94b7a5cf367740ebee35	Curve DAO Token	CRV	18			f	f	f	\N
\\x5b100a58a4e67fa1352099b9a1796fcb22f6b0e5	Lord Sonic	SLORD	18			f	f	f	\N
\\x5b3eadfa530fc305fe103dd8c21564dbc6503202	REDDO SONIC	REDDO 	18			f	f	f	\N
\\x5b4d34089c57eedba9ab421e3283c4d5f523fe27	Sonic	Snc	18			f	f	f	\N
\\x5b590e05450220b4a39b54b1ac86ec6a4690997b	BurnBit Token	BBIT	18			f	f	f	\N
\\x5bff88ca1442c2496f7e475e9e7786383bc070c0	Staked Frax USD	sfrxUSD	18			f	t	f	\N
\\x5e0de78aa8f62cba470039ff545423f726c606c4	USDp/frxUSD	USDpfrxUSD	18			f	f	f	\N
\\x5e26be93509c161de8989af290375200081ca023	HarryYehSonicAndreCronjeIvanRumakHusqvarna69Inu	LOVE	18			f	f	f	\N
\\x5e2b5e674239e9a68a9934fdd6bda4a91c140ad4	I'm fine	Fine	18			f	f	f	\N
\\x5ea03d1ad95db8f4ceff059916f2b4266f150e60	Newro	Newro	18			f	f	f	\N
\\x5eb7bfc2e2e29033bd3c17885c7c7ee0cebb676a	George	GEORGE	18			f	f	f	\N
\\x5ef53a16fe4532755bd783fe7db49b6de8eb608d	Brett	Tt	18			f	f	f	\N
\\x5f8632b70cdf03c87aa044fb6002920698eeb6e5	SKULL	SKULL	18			f	f	f	\N
\\x5fd9cd00c975ccedb4298a562d132fb2683164d9	SpinDash	SpinDash	18			f	f	f	\N
\\x6036ec1301533deadb26b3e4af83ebe549b6812a	Sonic Hash Art	SHA	18			f	f	f	\N
\\x6047828dc181963ba44974801ff68e538da5eaf9	Tether USD	USDT	6			f	t	f	\N
\\x60c7fe010a1e3bf04aeab2c142ae20e792c73cc6	Rainbow	RAINBOW	18			f	f	f	\N
\\x60d7023481cb22bf5e6a351fd4138cf155511e24	Duck sonic	Ducknic	18			f	f	f	\N
\\x61fa317ffed8cfe82d4369a42cfddd15bb8bf99d	HORSED	HORSED	18			f	f	f	\N
\\x6202b9f02e30e5e1c62cc01e4305450e5d83b926	Staked Stream USD	xUSD	6			f	f	f	\N
\\x62575f5d86c3fe490dcf3d981eb520b566da3b8e	Finvesta	FINVESTA	8			f	f	f	\N
\\x62581e080c99a5c2f279da9cc7f68d77500b5e07	flyingtulip meme	fly	18			f	f	f	\N
\\x63a522f6e7d5b96f7aebb74d2648545e9e14078d	ShibaPoconk	CONK	18			f	f	f	\N
\\x63b7f60f3f7a401e3bf46a400e00dda9d33da964	TOSHI	TOSHI	18			f	f	f	\N
\\x63c10405d939e03032436f3fea80d8fcc5e4c68f	Escrowed NAVI	esNAVI	18			f	f	f	\N
\\x63cdf20e2169cc52cc27455735bf2d870b8105fa	BLAZE	BLAZE	18			f	f	f	\N
\\x640098954cd939c6d7344951fc730c74c66b010e	Doge Base	DOGEBASE	8			f	f	f	\N
\\x641ff5d17178c3b9498133ebc264bb4170a04668	NSLP	NSLP	18			f	f	f	\N
\\x64445f0aecc51e94ad52d8ac56b7190e764e561a	Wrapped Frax	WFRAX	18			f	f	f	\N
\\x657830126f0fabb1f4682de551615436a61bab55	FLOW	FLOW	18			f	f	f	\N
\\x658a8b99837677a360842e3cdc0cbc99aaa8feb4	Andre Cronje's Dog	LUCY	18			f	f	f	\N
\\x65a35e51c72aabe4f43d71c129639236eb784e15	BabyWagmi	BABYWAGMI	18			f	f	f	\N
\\x65a3e654790a2b7ed80afca646caaebaa84db4df	Magic Internet Money	MIM	18			f	f	f	\N
\\x66091f330b7db7228c694956ffd3b531369bc030	Sonic Print	SPRINT	18			f	f	f	\N
\\x6693ea153d03a1fefc4e3f324ff19a385ffe9da4	Dady Finger	FINGER	18			f	f	f	\N
\\x66c516a4eb5bd08f0af294c3e65611a8d6d3a265	Barron Trump	Barron	18			f	f	f	\N
\\x66e535e8d2ebf13f49f3d49e5c50395a97c137b1	Molten	MOLTEN	18			f	f	f	\N
\\x66f69f79de1ac9c27fe67b8009c2366617c10174	LOVE	LOVE	18			f	f	f	\N
\\x6706adb93117c0a7235dcbe639e12ed13fa5752f	SHIELD	SHIELD	18			f	f	f	\N
\\x674a430f531847a6f8976a900f8ace765f896a1b	GSNAKE	GSNAKE	18			f	f	f	\N
\\x67c15e7b0845038bb51148c681b5337fa6d0bb18	c@t	c@t	18			f	f	f	\N
\\x67ea14404ae3e4b107fdcf48e6cfd06f3cdeb5fb	WTEST	WTST	18			f	f	f	\N
\\x6881b80ea7c858e4aeef63893e18a8a36f3682f3	NAVI	NAVI	18			f	f	f	\N
\\x6885dadc124b281b3aabbdb7f2f35c789d87c3ef	DeFive LP Token	DEFIVE-LP	18			f	f	f	\N
\\x68bcd26c25acab03d6b737e3a6007a93e8743748	goodboy	GOODBOY	18			f	f	f	\N
\\x68cf60d4f04542b3c535714bac8e147fbfbfb560	WE	WE	18			f	f	f	\N
\\x690d956d97d3eee18ab68ed1a28a89d531734f3d	DiddyScrotumFree	Moist	18			f	f	f	\N
\\x691933df88025157165ce7048a5b648432f63b54	morgan	MORGAN	18			f	f	f	\N
\\x69690ed6644b0e735c05b49034b6283ed5bb6969	Shedew Hegehog	SHEDEW	18			f	f	f	\N
\\x699a78d19b24d4687ecbbd88eae915f4816eab55	see me	SEE	18			f	f	f	\N
\\x6a5e7e9bcd908e2e900a295a0a8aa58d5a76cfb3	Panda 	Pan 	18			f	f	f	\N
\\x6abec6df8adcdf1b263c840077f02169e51d3828	Old Man	MAN	18			f	f	f	\N
\\x6b7486e1ddbe0cdf5375ecd0f178932d7149cad9	Sonic Super Cycle	SSC	18			f	f	f	\N
\\x6b8246475f0157ba8aefd63093ccb66634f58fd4	SONIC POPCAT	POPCAT	18			f	f	f	\N
\\x6ba47940f738175d3f8c22aa8ee8606eaae45eb2	SupraFi Staked Sonic	sS	18			f	f	f	\N
\\x6bcebed6f6c9fd8b270ddad0eac7425c743e3243	who	who	18			f	f	f	\N
\\x6bea2925188b477d56c3c34c5d303cbd72d12eee	Sonic Dollar	SUSD	6			f	f	f	\N
\\x6becc863f8b85f282fc0f0d9295902bec19b3596	Dumb	DUMB	18			f	f	f	\N
\\x6c3a3bd53b61da587d0eb3fd06c2e0d05ba23588	Sonic Gang	GANG	18			f	f	f	\N
\\x6c5ac656a4bf4e91818dd3346f473b9486e5e991	paradigma	DIGMA	18			f	f	f	\N
\\x6c5e14a212c1c3e4baf6f871ac9b1a969918c131	Aave Sonic wS	aSonwS	18			f	f	f	\N
\\x6ce32b9303e117091eb1f6a03afeda7e5c26b0b8	Rabbit & Cheese	RABBIT	18			f	f	f	\N
\\x6d32e502e5444b9884c728eb38e853c8d803a301	Sonic Kart 3DX	KART	18			f	f	f	\N
\\x6d44cfe83d1300bb9c288ce2293e7ac357c3f4e5	Bul	Dog	18			f	f	f	\N
\\x6d694bca9ff0dc406dd1f8a0c434b9cfa7eae1ce	Curetopia	CURES	6			f	f	f	\N
\\x6d6ccec298139c88009116af9c9da823d84b8ef0	WESONIC	WESONIC	18			f	f	f	\N
\\x6d85ed68f0b521ee7438fe61a7ccbd6814ea10fa	FIGHTING	FIGHTING	18			f	f	f	\N
\\x6da040983434597c6721e6af1d06553f877e00cc	MARSH ON SONIC	MARSH	18			f	f	f	\N
\\x6dc68887b140c80ac153e20ce1cb2e608f03d6ea	Looking 	LOOKING	18			f	f	f	\N
\\x6e4e9a2c6df86387d2b731c46595b7e331b6d989	WAcat	wacat	18			f	f	f	\N
\\x6e59e180ccd6bab042cbe8a6cbbb2660a2ed9e8e	Fat Sonic	FatS	18			f	f	f	\N
\\x6e8aa1539bdcacef3bdbf54ac65bc13db57312fd	Cody	cody	18			f	f	f	\N
\\x6e9fc871e3bf717250ec74cbb7b86385f40e6aa0	fill your bag	FILLBAG	18			f	f	f	\N
\\x6eb34dd562af0899386f538d9cc22bcce3f18d27	Bunchy	BUNCHY	18			f	f	f	\N
\\x6eb7211cd6b60e26d90f26914b2a9593a8afb560	Jail Sonic	JAILSONIC	18			f	f	f	\N
\\x6edc69fde15430e4b50ea7f400568e24d04f4154	Gravity Stars	GRS	18			f	f	f	\N
\\x6f1c7c20ba025d713ace39a03e46084424e3f049	Yramidcoin	YRAMID	18			f	f	f	\N
\\x6f2c739ae2e80d667e54c8abd3b20d5b20c63d8c	Blue Kirby	KIRBY	18			f	f	f	\N
\\x6f59488b3e000136abbb322dd91fa55e1c53c83a	BLACKBAT	BLACKBAT	18			f	f	f	\N
\\x6f87685e50c133de1e25cb8064eceaa239f420b2	SONIC SKY	SKY	18			f	f	f	\N
\\x6f931ff5e4183c0d1dc6947fa1515ed9816711fe	Elonic	ELONIC	18			f	f	f	\N
\\x6fb9897896fe5d05025eb43306675727887d0b7c	HEDGY the hedgehog	HEDGY	18			f	f	f	\N
\\x6fbaee8bef2e8f5c34a08bdd4a4ab777bd3f6764	Amped LP	ALP	18			f	f	f	\N
\\x6fc50ad737139e2b1f9ce1d34e9f95946329a504	ANON	ANON	18			f	f	f	\N
\\x70317fc7b09dfea57f56f7e65820368bd976b342	Sonic Peng	SPENG	18			f	f	f	\N
\\x7035f4a459128a56800894f125715a686c6a464e	Claim at: sonic-eligibility.com	Sonic Airdrop	18			f	f	f	\N
\\x70df34ba7e0726487a5ef2592281ca78f86b589d	Pepe wizard	PEWIZ	18			f	f	f	\N
\\x70f33752b86f79689087c70a9be681cedc215842	fox ai agent	FOXAI	18			f	f	f	\N
\\x711be5aa746fa406d25c1c85e4b74c9e8995a200	GammaSwap V1	GS-V1	18			f	f	f	\N
\\x712e0282040cc68fea16755e22af1138dabf8a8d	Sonic Family	FAMILY	18			f	f	f	\N
\\x717cf4f212fbb8f9716596251402ba77d890a860	Tiny	TINY	18			f	f	f	\N
\\x71add2cbee5b2ba91c9371719777df736fd9ba2a	SHADOWMAN	SHADOWMAN	18			f	f	f	\N
\\x71cb334d74c5c43a3b927e0d33cb87395e15ab52	Deliland Governance Token	DELI	18			f	f	f	\N
\\x71cd3a73b010effb6ad17ab58f6a0a89008c947c	MAGIC MONKEY	MAGICMONKEY	18			f	f	f	\N
\\x71deb5aa43ff6ab914e9f3bba12a6f5da4d0301d	Haunted Wonderland	TIME	18			f	f	f	\N
\\x71e99522ead5e21cf57f1f542dc4ad2e841f7321	Metropolis Token	METRO	18			f	f	f	\N
\\x71f42afa300d4eff4a8065104abcb3f2d74d154e	Bitcoin Bread	BREAD	18			f	f	f	\N
\\x71f643d62d70e514c7638b816015f4dffe0ca447	Infinite Sonic Glitch	ISG	18			f	f	f	\N
\\x7228ce0e9972d67f2bbc9d0a89a6514b8b750dcb	Amy Rose	sGF	18			f	f	f	\N
\\x723efb3040ae7734c43797cf97d788ba8880f8ea	PFTT	PFT	18			f	f	f	\N
\\x72e4d0ece3beef2a54eb903240bbede413230483	DOGE FATHER	DOGEF	18			f	f	f	\N
\\x72f15dba78f3bef26eb00e10f47bfe77d472f80b	PLUG MATE	PLUGMATE	18			f	f	f	\N
\\x73d6b178cb87b97484243400c9750cf7d1eeede8	MICKY	MICKY	18			f	f	f	\N
\\x73ef7b8637ca0d1471f02827a0966bf2baa2a028	MOUSE MEME AI	MOUSEAI	18			f	f	f	\N
\\x73fe5f1bf3511c837e2bd569292c9b10ec853a8c	Rodecorat	RODECORAT	18			f	f	f	\N
\\x744659f61dfc2f9d35f99ed8a67f3e84d741dab5	Caloric	CALORIC	18			f	f	f	\N
\\x74ebdc16d36d1820ba014c2f273bd03796ad30c3	Sonic Smoke	Smoke	18			f	f	f	\N
\\x750c7b3aef5345040fe5ae447f47bf7e91fbf057	Biri	Bri	18			f	f	f	\N
\\x75343565142594f9d4bd80ed136c222284560f9a	Sonic Wave	WAVE	9			f	f	f	\N
\\x753902499557ecb1fe8a0d167f9a534c479eec70	SZEROS	SZEROS	18			f	f	f	\N
\\x755ab313653da18555a4ef3ecbd1c1bb5e161c80	WELLCAT	WELLCAT	18			f	f	f	\N
\\x7566858c2b6d79fd8d7a205b6c8e9515ac132043	SENIC	SENIC	18			f	f	f	\N
\\x75e9e775646ba1f957c0cca836c0b30addf858d9	NOOB	NOOB	18			f	f	f	\N
\\x7659af2b1268e7dd25dd4bc4767f40bd55a5a69f	you bet Your Life	BETYOURLIFE	18			f	f	f	\N
\\x76979029d412ea37bf65c806693f83b72ada1dfe	supper	SUPPPEERRR	18			f	f	f	\N
\\x76d3b3b677e33bd7a333272c87013e1391590ba7	NIVEA	NIVEA	18			f	f	f	\N
\\x76e2236647148be3ed70117e2801612b7fa3bd79	SonicAI	SonicAI	18			f	f	f	\N
\\x76f2e9c3afb4ba0337b8d2ca961dbe851fcc19fe	TEST3	TEST	18			f	f	f	\N
\\x7732cda61c9f7852c8a016b815f07ccd067a918f	Sonic Kings	K	18			f	f	f	\N
\\x773f1594957a4c8515cd912a42e5575579cc0e7f	Farcaster Fans	Farcaster	18			f	f	f	\N
\\x775e95691dba86b84aeb4ce1654b153eb048b7c7	DOGINME	DOGINME	18			f	f	f	\N
\\x77728aa3422eba65a9e018df8ebd0d0052e5f7fe	Cat And Froggy	CAF	18			f	f	f	\N
\\x777cf5ba9c291a1a8f57ff14836f6f9dc5c0f9dd	Solidly	SOLID	18			f	f	f	\N
\\x77904e271b9bbde2eea79533716ca7afd4e74e3b	Pixel Bird	PB	18			f	f	f	\N
\\x77cf6a642169f5b11179bf779b3615dd0650372b	The Black Sonic	Sonic	18			f	f	f	\N
\\x77fe89f39a483a241503785609d0f908d5a74af1	beard	BEARD	18			f	f	f	\N
\\x780ae01bceeec83355e9cdfd22678413fede20f1	HOLD	HOLD	18			f	f	f	\N
\\x7893b48b1ad005d6413802ac39895d0dac6b4b0e	Mikul Koong	Mikul	18			f	f	f	\N
\\x78a76316f66224cbaca6e70acb24d5ee5b2bd2c7	Stability	STBL	18			f	f	f	\N
\\x7952df0d7ddaa6f0b2ae8a60312a136eab0a2eeb	Based Lady	LADY	18			f	f	f	\N
\\x7993b8d0cff5d2b50763ae0728e7618f4f82b6d1	Wagmi Bitcoin	WBTC	18			f	f	f	\N
\\x79bbf4508b1391af3a0f4b30bb5fc4aa9ab0e07c	HeyAnon	Anon	18			f	t	f	\N
\\x79eb20f2bd8217b74057f42540d88a4157ca5ae5	cactus bicoin	CACTUS	18			f	f	f	\N
\\x79f29ba330d39fe4afe20b65ca273e838035343a	Rich Pepe	RPEPE	18			f	f	f	\N
\\x7a08bf5304094ca4c7b4132ef62b5edc4a3478b7	SonicEco	ECO	18			f	f	f	\N
\\x7a0c53f7eb34c5bc8b01691723669ada9d6cb384	SpookyToken V2	BOO	18			f	f	f	\N
\\x7a5c61047ad8fa4a743c75eb46a01300c7c9dada	Dawae	DAWAE	18			f	f	f	\N
\\x7ad5935ea295c4e743e4f2f5b4cda951f41223c2	Sacra token	SACRA	18			f	f	f	\N
\\x7b0a41f0c17474e41a0c36c0bf33b9aed06ee9f5	Sonic Name Service	SNS	18			f	f	f	\N
\\x7b265b1b467bbfe159762a17a7aed143ed9ed967	Super Power Generator	SPG	18			f	f	f	\N
\\x7bf26df0e9db4f70f286c39a9cd3a77cb7407aa4	The_Herd_Mentality	SHEEP	18			f	f	f	\N
\\x7bf62848e366b170376a0b15505f0a53f70ad4e4	XEYET SONIC	XEYET 	18			f	f	f	\N
\\x7c02421e0eb29a886df824acba9200158d8f1f1c	BoomSonic	BOOS	18			f	f	f	\N
\\x7c5a09cc1e34240f003d5ceb2a124b06bc247a34	SONIC GHOST	GHOST	18			f	f	f	\N
\\x7ca2a584c59cf7c7ba8e2a80a6c1d2e6ed01495e	genius man	GENIUS	18			f	f	f	\N
\\x7cbfa8deb530d0134f1acdbff03d874c096f902a	bootysnic	BOOTY	18			f	f	f	\N
\\x7cfa133027da0962017b8c80ba4cc08ae8ef15ea	Versus	VERSUS	18			f	f	f	\N
\\x7d01d6e55602fa7d5353bf3970120855e2037bf4	IMGx10	IMGX10	8			f	f	f	\N
\\x7d1b380513a6a1c2360fc2b8a22043a7eb6130fd	PWUP	PWUP	18			f	f	f	\N
\\x7d261158bcf2e62549a246a21c791c1604498ea7	Monad house	MON	18			f	f	f	\N
\\x7e347a505aafcc030ea737b7f2925f3dfe1316d4	BEER COIN	BEER	18			f	f	f	\N
\\x7ec4d4ca7c8eecd342015c0480ea104abe0ba460	Andre Cronje	ACE	18			f	f	f	\N
\\x7edbbd94a778b958039eaab6a31d98683ee3c0b5	SONCATI	SONCATI	18			f	f	f	\N
\\x7f144f8691cba3d2efd8e5bcf042f9303ee31a46	Aurum	AUR	18			f	f	f	\N
\\x7f883da3b0d77978075f7c9c03e1b9f461ca1b8d	Muttski	WOOF	9			f	f	f	\N
\\x806eb1cf7fda12037ef77a6bf1b43fb5d5c83d34	WIBE MOUSE	WIBE	18			f	f	f	\N
\\x80a3c3253a502e1b7d5e058bfa1572398ee16788	Tomb Finance	TOMB	18			f	f	f	\N
\\x80eede496655fb9047dd39d9f418d5483ed600df	Frax USD	frxUSD	18			f	t	f	\N
\\x818eb5d6a01e1b45663c29bb9cd326bd265c7939	BenevolentSniper	BenevolentSniper	18			f	f	f	\N
\\x81b75908ccf7d00dd80400a00888ea5725c764a1	TONIC MAN	TONICMAN	18			f	f	f	\N
\\x81ba2c465076d704e49e56665f53299c827d8a6e	Nine Tails	9TS	18			f	f	f	\N
\\x81fae0ef10f391450f9b59e21c8115485b9f73cf	Polter S	pS	18			f	f	f	\N
\\x82379ab48c75725c0e8438e79a552a7fbde81843	Sdog	Sdog	18			f	f	f	\N
\\x82d170ca324a8def05c727715724f528b980a666	Game on Sonic	GAME	18			f	f	f	\N
\\x82e5a4fffb5020400251d9ece553859c6ee43a9f	The Legendary Hedgehog	TLH	18			f	f	f	\N
\\x833f4748290119edfe5eacbebd164f9219368fcd	Cool Guy	COOL	18			f	f	f	\N
\\x83cd0d321071215b4f97979a46b36af33c0c5890	Mikey	Mous	18			f	f	f	\N
\\x83e4ae9e4b704a15ab62e0d77aa430d594e093de	Sonic Farmer	SF	18			f	f	f	\N
\\x83fbe6b9e13623781a6a594c9ecb68bd4962c5a8	Panter	Ptr	18			f	f	f	\N
\\x84617b583f9ad488036bcb1df62faae44bb41c78	MiniDoge	MINIDOGE	8			f	f	f	\N
\\x84931ca164a705106b098433fefb10d55fd21dd9	Knuckles Inu	KNUCK	18			f	f	f	\N
\\x84ecc6be573f15991736131f924f7bf571ed3b60	Pendle Market	PENDLE-LPT	18			f	f	f	\N
\\x8514932b2508b7cd17ff021e12705f651fff20a5	LISA AI	LISA	18			f	f	f	\N
\\x851a56aeea6242fa16370829b8c70841a464275f	KillBlub	KBLUB	18			f	f	f	\N
\\x8536115675c19b48959373228243eb84315f8a57	Baby	Bby	18			f	f	f	\N
\\x8596375f117512d5ed7c563f00ef6d9955572b16	Ninja Sonic	NINJA	18			f	f	f	\N
\\x85a7b522ec11b4f24d85fbfaf1ebda5227cb3af4	Lil Frog	LIL	18			f	f	f	\N
\\x860be20e13c4c7ad6087334b5ebbd840f129dfc7	sky cat mask	skymask	18			f	f	f	\N
\\x8638c6c451f4258d1da9fd5435bfb5618ccc3355	CATBAT	CATBAT	18			f	f	f	\N
\\x871a101dcf22fe4fe37be7b654098c801cba1c88	Beefy Sonic	beS	18			f	f	f	\N
\\x873e509a21b106937472834201d653ba62951c7e	Shrimp Token	SHRIMP	18			f	f	f	\N
\\x8748d221ca477cd3b4af3229991b3c4fad0ce312	Amethyst	AMTH	18			f	f	f	\N
\\x875dba9d3c36a84ac2ff7b641eea609b5fc339fe	BLISS	BLISS	18			f	f	f	\N
\\x87fd54e3e8b469a7e3791023da1b697ffd208ed5	Orb Projject	ORB	18			f	f	f	\N
\\x885115e342f55df7be8f2c54d6f4b32a7c2a4301	SAFEBAT	SAFEBAT	18			f	f	f	\N
\\x88633688a79654dd39e4ba2065784e7b6f07b0bf	Vechur	VE	18			f	f	f	\N
\\x8863a585878827638451e7ca2d1a851f50135c4e	Test Token	TEST	18			f	f	f	\N
\\x8885d6684120aac9520afbcdbccd47079032f069	MEEP	MEEP	18			f	f	f	\N
\\x888852d1c63c7b333efeb1c4c5c79e36ce918888	Infinity	8	18			f	f	f	\N
\\x88cf20e8f259dcd9a9825051bcca98fc52036133	Cian Protocol	CIAN	18			f	f	f	\N
\\x88d76f2ec3bca2a3a942dec5c39cfe5c1c5f1457	ai kill human	AIVSHUMAN	18			f	f	f	\N
\\x8921849fe7902d0dd5f5b451ff8ee6c0478d06b4	Breet Decarbonizing	BREETd	18			f	f	f	\N
\\x89353a2f553b928cebb48379efb849ea6489329c	Bridged USDC (Lucid)	USDC.e	6			f	f	f	\N
\\x893a5f9ca92ca721089b6dab44949dbd70cbc711	Sonichu	Sonichu	18			f	f	f	\N
\\x893c7570660a79eddbb1cad0a530e6a16a052d9c	WAGMI	WAGMI	18			f	f	f	\N
\\x89aca45fc6f41bbaed144dca89b10aaf9d4e8284	sithosi Defi	SITOSHI	18			f	f	f	\N
\\x8a3b1cd8d0decf649262e56ece6b339e59f350db	Metropolis Sonic GEM	MGEM	18			f	f	f	\N
\\x8ad39144b37741573f85aa03d6c3e817a0054161	Fate Adventure	FA	18			f	f	f	\N
\\x8b0be7a76db4325ba8f6b49611f19424bdcc647a	WAGMI	WAGMI	18			f	f	f	\N
\\x8b4df5f3e5968e084297623ae3e4ebbecae76a07	MFERKEY	MFERKEY	18			f	f	f	\N
\\x8cf5574f431686aca87bb393d8e50d77a5c51618	lazy fish	FISH	18			f	f	f	\N
\\x8d1c87ea5c16c64b1112cc65af1db6ef1ab7fcc9	stolen ai	stolen	18			f	f	f	\N
\\x8d2c72ecca604589220d29e74e6e9b0798d3fedf	GACHI	GACHI	18			f	f	f	\N
\\x8e2202dd0f07e2674fc93b8384a80243372f3b30	Pop	Pay	18			f	f	f	\N
\\x8e95b0d546eaf163fc44f2398c4de1bd6c5d7163	StableJack Point Token - Season 1	StableJack-Point-S1	18			f	f	f	\N
\\x8ea2315ad2d9e71c30dd49f82fe080054e22cce7	PUNK	PUNK	18			f	f	f	\N
\\x8ebd1b900b80242ce00961e0e3661acae8132fa8	PEPE ALONE	PELON	18			f	f	f	\N
\\x8f0eeb614e09c7d679d7f9603af87da951f2d6a3	suneo coin	SUNEO	18			f	f	f	\N
\\x8f1b4f261f6e417f90cd9e223ebbf171f05d812f	My Chad	MYCHAD	18			f	f	f	\N
\\x8f1e2f8a3da58677323d69a18b28b849e5b456c4	Built On Etherium	BOTH	18			f	f	f	\N
\\x8f8f66f634f85887882431a7d96f10d270ca8fee	Green Hill	GHILL	18			f	f	f	\N
\\x8f9b04c81a4542986c11a43f0a07a7d11435ac3c	BlockDag	BDAG	18			f	f	f	\N
\\x90250c6b0f09aa203665c9b7121c89aac16f8d26	RetroSonic	RETRO	18			f	f	f	\N
\\x90d9953bf30c18c417f247e6a61c089abba1c822	Sonic forge	SFOG	18			f	f	f	\N
\\x90ee9af92fe647f7cc44d1fdf2234ab6c9036e1f	Squbidu	Sbu	18			f	f	f	\N
\\x9154d3acb082cb66c78ef2c7000d85138aa0b79f	Smol Pepe 	Pep	18			f	f	f	\N
\\x9189c58b73268f9b9c83ef503c70c96df6fd7468	Panda Devil	PAND	18			f	f	f	\N
\\x918c7d950e70a832aff852ef107aa895d31c115f	CATIZAN	CATIZAN	18			f	f	f	\N
\\x9203ec03198dcb19389c039b5d73b1c87fd1b4d8	Sonic	Sonic two	18			f	f	f	\N
\\x92405bc58ac4c1ebf43d69bc7ca3cddfc335920e	Accelerate	accelerate	18			f	f	f	\N
\\x927019a6756968a20114905ee5f291caa4dd483d	THUNDER	THUNDER	18			f	f	f	\N
\\x928e87fc6a92f9d0b376549f0c39754eefc39c7f	sanic	sanic	18			f	f	f	\N
\\x930441aa7ab17654df5663781ca0c02cc17e6643	PT Aave Sonic USDC 14AUG2025	PT-aSonUSDC-14AUG2025	6			f	f	f	\N
\\x930a5dd5684ac164775e0a56bd899692f1223e2f	Silver Street Bets	SSB	18			f	f	f	\N
\\x9315b5b6296c6e8ab68bfeb74fdc7ae0d22ec6f0	Apes Win	Apes	18			f	f	f	\N
\\x93bfd2efb0e9792c0937b8eb92b23e1c8f066dba	Slim Shady	FVCK D4MN 1T	18			f	f	f	\N
\\x93cd403693da40d27188714a872943f717e3c543	SONICBEER	SBEER	18			f	f	f	\N
\\x9414e1c9e01e6e5e9f4abd5f2415e0f10f44a473	Impermax Collateral	imxC	18			f	f	f	\N
\\x946d4f8f76317321812a1c26b1866ac5070487a2	TermiAi	TERMI	18			f	f	f	\N
\\x949185d3be66775ea648f4a306740ea9eff9c567	YELToken	YEL	\N			f	t	f	\N
\\x94b999e05d1361a802ad6690c1b1ae3426a4e1a6	Sonic IndeX	fSIX	18			f	f	f	\N
\\x94bed26cf0a745bc8d784dcb010ba34bd0eb7114	SONICO	SONICO	18			f	f	f	\N
\\x94ce6619669610fd5431342e9ef56ad447c47dcd	ANDY	ANDY	18			f	f	f	\N
\\x94de598ac3bd4e2cd2fb11d446e39b615323d504	blorp	blorp	18			f	f	f	\N
\\x94fe563773c5be3600addc615b5b5dd80d936674	The Daimond	Daimond	18			f	f	f	\N
\\x9543219b97166fccde6379d288280de591410cb3	Abstract art	ABSTRACT	18			f	f	f	\N
\\x969f3b316c353765b9673d810b1880addebe6e3a	borb	Borb	18			f	f	f	\N
\\x96ad01e81dd0e73e8b296fa5ce7957aed9b7e2a8	BABULLA	BABA	18			f	f	f	\N
\\x96be64c52da43d0ec87fe59aca5c4e6b87b0b005	ECKKO 	ECKKO 	18			f	f	f	\N
\\x96c87628595bc537d6a4c280270d69f8718cd7c9	Oink On Sonic	OINK	18			f	f	f	\N
\\x977509a15304c857a03a216132038a29233191f3	Labubu	BUBU	18			f	f	f	\N
\\x97a0b6975e1c52a0cb79fe3f7be269cdeb297659	United States America	USA	18			f	f	f	\N
\\x97a10beebb25e0ebfa55ca0a7d00e37afe957dea	Stout	STTX	18			f	f	f	\N
\\x97dd8f71888318b4ef417da0252750b9de6fbb92	LADYSONIC	LADYSONIC	18			f	f	f	\N
\\x97e4254828c23f0a4886bc72a4296f5f4a5f431d	Fatdiamon	FATD	18			f	f	f	\N
\\x97e6d1672e5cbcf251bdde6132dccb1c7fca3c26	Bullic	BULLIC	18			f	f	f	\N
\\x97eb0332e2dd88d9d450b8aa78336afc0b092506	Dragon meme	DRAGON	18			f	f	f	\N
\\x981bd9f77c8aafc14ebc86769503f86a3cc29af5	Tarot	TAROT	18			f	f	f	\N
\\x98722d5ce6186a008d09ba567aaf4e40b511580c	Sonic Printer	SPRINT	18			f	f	f	\N
\\x990c3510b2b440e83482550b6d9ba5f8452a91a9	LAVA	LAVA	18			f	f	f	\N
\\x995e5e3efed5042a391e9cce41725044044ee86b	Vested NSLP	vNSLP	18			f	f	f	\N
\\x9990de39ca46151150e392ca96eb349d0f549166	SuperSonicSpeedDemon	SPEED	18			f	f	f	\N
\\x99aac0966ec3f667c85e9fd2dfc6b8f3e2c896b5	Sonic Goat Milk	SMILK	18			f	f	f	\N
\\x9a08cd5691e009cc72e2a4d8e7f2e6ee14e96d6d	Stability Gem Season 1	sGEM1	18			f	f	f	\N
\\x9a3c423f1e67c6cf1dd5f04811b8955755b30eba	Mafia on Sonic	MOS	18			f	f	f	\N
\\x9aa1963828b0c933d7196ba13f8cd8e6c1d15ca0	BootlegMetalSonic	BOMIC	18			f	f	f	\N
\\x9acab9aeb6c79092b4384c55297ca36591a0f88a	Super Speed Sonic	SSS	18			f	f	f	\N
\\x9af092fd69e341a651725f89cc5510a22e40e614	Blaze	Blaze	18			f	f	f	\N
\\x9b01ea426f7d4830e64ae1a2f4f9dc6ea7fc056c	INDI SONIC	INDI	18			f	f	f	\N
\\x9ba9f44f288b68fd9c41ffc58f3e351d3cc3aa83	Gakeru Toys	Gakeru	18			f	f	f	\N
\\x9bcea390ff97e0d3362bf726820776a4df8add9a	Uppies	UPPIES	18			f	f	f	\N
\\x9bd99f2aaa6e230324f96d96c4aa514a4d6b098a	BORKO	BORKO	18			f	f	f	\N
\\x9be260e718548633709c603e9d5bd0eee89892d5	CINOS	CINOS	18			f	f	f	\N
\\x9be5761227432b114fa464815dfbe16b6d16ef88	SANIC	SANIC	18			f	f	f	\N
\\x9c1380658fe2fda22a574b269b71e7e066562821	BLUR	BLUR	18			f	f	f	\N
\\x9c4aa7547168743b064d2c59a14138c7a8e5043e	Working On it	WORKING	18			f	f	f	\N
\\x9c507f61f6108606a001c8d738e15b30c3f4c119	Fanties	Fantie	18			f	f	f	\N
\\x9c5100ba377e3e9db247f6d4bc7ffc9c24b59d08	SonicSuperFly	ZUPA	18			f	f	f	\N
\\x9c7e21498cde024b550af91ae17ff4ed67c16510	Tirex 	TRX 	18			f	f	f	\N
\\x9cb897f55319658690cc1b831948416255b464de	69/420	69/420	18			f	f	f	\N
\\x9d47ffd416c4ef468eef34c3763891f1d918055b	cliza	CLIZA	18			f	f	f	\N
\\x9d549c39e5e1a0e7ef41d4b7d74c49f976102e36	Stable Jack	JACK	18			f	f	f	\N
\\x9d5dd5f5fdb41ea4d2f16496edfeb23e23cd9312	MATRIX AI	MX	18			f	f	f	\N
\\x9e05bf8c3d7da7e0555b0f7bc2cb652458221304	BAT ON SONIC	SBAT	18			f	f	f	\N
\\x9e0f89bc1b59e2c3e698656b35feb2a19d7bd890	Safemoon at sonic	Safemoonic	18			f	f	f	\N
\\x9e183bcdd82651458ec4e8f419c397765dc83841	RED SONIC	RED	18			f	f	f	\N
\\x9e1fbab9d9e6902d8337e5e45c8d0a55c28a02e0	Bloody coin	BLOODY	18			f	f	f	\N
\\x9e5a86de8d3853bb55812605d631b9434097c0dc	PYRAMIDSCHEME	EYE	18			f	f	f	\N
\\x9e87f68cea9e7737301df04c15b15c279a125d9f	stiky	stiky	18			f	f	f	\N
\\x9ea457450b96678fe698e12f409d621b5271270e	FLOKI 	FLOKI 	18			f	f	f	\N
\\x9ee8174e320bfad1492c335633d320b788b8dd0b	swastika	卍	18			f	f	f	\N
\\x9f0df7799f6fdad409300080cff680f5a23df4b1	Wrapped Origin Sonic	wOS	18			f	t	f	\N
\\x9fb76f7ce5fceaa2c42887ff441d46095e494206	Wrapped stkscUSD	wstkscUSD	6			f	f	f	\N
\\x9fdbc3f8abc05fa8f3ad3c17d2f806c1230c4564	GOGGLES	GOGLZ	18			f	t	f	\N
\\x9feaf0e22bbc751865940c7733273b4413f2abf5	loodie	loodie	18			f	f	f	\N
\\xa04bc7140c26fc9bb1f36b1a604c7a5a88fb0e70	SwapX	SWPx	18			f	f	f	\N
\\xa0b0cbffed77e57e946fb1fb875b28edd0d0cc6d	Staked DUSX	stDUSX	18			f	f	f	\N
\\xa0da76bf3ac342b66ed2b4d70e544bca947a469e	Skane Queen	SQUEEN	18			f	f	f	\N
\\xa10c81bce295f414aab984495dbddafdb470433a	MATRIX	MATRIX	18			f	f	f	\N
\\xa2109633b3f7e126d80eba209ad0b756facacbaf	blue child	BC	18			f	f	f	\N
\\xa213d5e4c6e287fd96a8e2306e2143aa57a0c0ff	Blaze The Cat	BLAZE	18			f	f	f	\N
\\xa25bdcc76ad1cd6ae3cfe7d2dac830922298c653	Tiny	TINY	18			f	f	f	\N
\\xa335ce3d0c30c61d2f73df8858a88f32b737566b	hbb	bbbb	18			f	f	f	\N
\\xa35d57d11f8c37a53a4c09258ffa14f49ccfbef2	APE JAIL	AJ	18			f	f	f	\N
\\xa3f6c6183354e3116e034ae026379dd9de871aff	TST2	TST2	18			f	f	f	\N
\\xa4f70a5beaeb7b782e2c53cd9b3d4951ee976a57	PENGON	PENGON	18			f	f	f	\N
\\xa5069f209838041b26cb4f07030d6ee3ba7aff48	DYOR	DYOR	18			f	f	f	\N
\\xa51f917866ec95a2c6fdda41860facf9d848c70e	sheduw	sheduw	18			f	f	f	\N
\\xa555b5bb3085aa18f8305d66081ec91339b24117	Eat this	Eat	18			f	f	f	\N
\\xa5808877e55ec72dbd4bceb935436f53de3b99e4	TINY	TINY	18			f	f	f	\N
\\xa59595d1b7a5d93a92ba623c718e5b4de2dadf5c	ZORB	ZORB	18			f	f	f	\N
\\xa5c505211bdbd9846a25534e545002e3eece8730	Speed	SPEED	18			f	f	f	\N
\\xa5df066f29b2d0266ebb28f293c85a84668da0c2	SONICCATI	SONICCATI	18			f	f	f	\N
\\xa62759c012ca843f2fc18dc49b1d3a1aad5e61ca	CALSAI	CALSAI	18			f	f	f	\N
\\xa69293f4f184d168abd3233645143682652066cf	UNCHHHH	UNCHHHH	18			f	f	f	\N
\\xa70d150bd6671b2512e4d57763a32e8abb22e39b	ENDER KRONJE	ENDER	18			f	f	f	\N
\\xa71c3aba8167ad1bf375a40ead67d6c4cf984ca4	SS	SS	18			f	f	f	\N
\\xa7a806ec8a8224a094518783bd0d724291b2cb47	TrumpCorn	TRUMPCORN	18			f	f	f	\N
\\xa90ed16e6e4938069d40b3a3fb7516e050d79957	Lady	Lady	18			f	f	f	\N
\\xa925f8fe8e5acc9fc01344faa4e655f4b7d5edff	SONK AI	SONK	18			f	f	f	\N
\\xa92b5668dc857d8a4094b8bc95971db9e0eb3e6f	Ring	RING	18			f	f	f	\N
\\xa92ffbd7c7c0dc9e9ff20bb77e49174d7e15b32a	ARENA	ARENA	18			f	f	f	\N
\\xa9415948f29f1d44896d100b7f31ebd1382368fc	welcome	WELLCOME	18			f	f	f	\N
\\xa9775e3a207e593346d3dbb7990b9aa56c3aceb0	9TS	$9TS	18			f	f	f	\N
\\xa9c4e239d100107f19b0fcee38cf06671ff29cbd	Frog on sonic	Fronic	18			f	f	f	\N
\\xa9e0a373e62c10f28c062a15d64b4b90dbb454f3	Little Girl	MOCKINGBIRD	18			f	f	f	\N
\\xaabb75e7ffd419e6446a6ae1eb1c4fca5a7abc79	TRUMP SONIC	Trump	18			f	f	f	\N
\\xab320808fb76771c15df9d714696ecf8f432cfe4	swonic chad	SWONIC	18			f	f	f	\N
\\xab478cb1c351253d5b76265826eb72b059432ee4	KNIGHT	KNIGHT	18			f	f	f	\N
\\xab51bf7e0bfde766d4700f01816e4462c7bf2b5d	Apple sonic	APPLE	18			f	f	f	\N
\\xac000000a4a16f4f3932c048dfc3b03f2d04e810	Percent	%	18			f	f	f	\N
\\xac3eca51da51304c76ff486a225638bf816a5f04	Anon Reserve	USDa	18			f	f	f	\N
\\xac611438ae5f3953dedb47c2ea8d6650d601c1b4	Amped Finance	AMP	18			f	f	f	\N
\\xac9ef66dc75e5340304d5cc48e185ff5262ae3ac	Fuego	FUEGO	18			f	f	f	\N
\\xadbb37711170612864908d641f4b41347c46b92b	Lenny Lion	LENNY	18			f	f	f	\N
\\xadd739583aaa111f54a70520e174ab385dc8e188	Cuctus	CUCTUS	18			f	f	f	\N
\\xae2ce8019e6b15d93d0e263a5b18bc995b67b890	IMGAW	IMGAW	18			f	f	f	\N
\\xae350a6edee7d4479cc903a9484703d466734b6c	Coming Up Coin	UP	18			f	f	f	\N
\\xae8071682596074f0a260f22a1052d6969acf3c5	Muttski The Dog	WOOF	18			f	f	f	\N
\\xaeda962f483b4453e3f6a9521e05ead4934a3d31	rrrobotnik	RRR	18			f	f	f	\N
\\xafbd4bb9ccea25843a0b23c626c89369b5c1c200	Derp	Derp	18			f	f	f	\N
\\xafbf841e6db05dfe2df5bc78251c4aeee1cc34f6	Carti Wif Album	CWA	18			f	f	f	\N
\\xafc6967971570e1af98edcb1906450267f3324bb	PENGU	PENGU	18			f	f	f	\N
\\xb000b000801cadb2af18f039b185644975ed57ce	BUBBLE	bubLZ	18			f	f	f	\N
\\xb0695ce12c56aae40894235e2d1888d0b62dd110	DeFive	FIVE	\N			f	t	f	\N
\\xb06d3f52030d38ecee72b9a27954f0c0309e5727	trst	tsrst	18			f	f	f	\N
\\xb07d9aee5a568e4c10230ac9ea60b3f0ed29ddcc	Cape Dog	capedog	18			f	f	f	\N
\\xb0cca23d57603bbb5e9bc20c999547baed4be791	Just Grok Coin	JGC	18			f	f	f	\N
\\xb0e5869763c7df2513c761fb8bbf09bb05bb1830	MAGABRO	MAGABRO	8			f	f	f	\N
\\xb158bbdcd024a7a0d2a5b3a3b92f9243598e7ed0	Eminem 	Emi	18			f	f	f	\N
\\xb161fe49deb1bda8e3a4a484d5ccd927a35a7dde	SurvToken	SURV	18			f	f	f	\N
\\xb1e25689d55734fd3fffc939c4c3eb52dff8a794	Origin Sonic	OS	18			f	t	f	\N
\\xb1f9f97ee580448d6019b300dcf21361ffe451cb	Botify	Btf	18			f	f	f	\N
\\xb248ae22c233c4a5bd7e419be1d9fcc7f3704a40	KORKO	KORKO	18			f	f	f	\N
\\xb2a909b8bcce9b30bbc9d4c748fd897d6ad9c285	Ruggie's Pizza	RUGGIE	18			f	f	f	\N
\\xb3804bf38bd170ef65b4de8536d19a8e3600c0a9	HOG	HOG	18			f	f	f	\N
\\xb3d571b8f8729670e4ec73a95167df224edd0a7c	FLASH	FLASH	18			f	f	f	\N
\\xb44730a1ca10b7ae5d864c12dc3bcade53201a33	Blue cat	BLUECAT	18			f	f	f	\N
\\xb466012782ec33c983ad73d6f34832b04d801519	Sonic.exe	SEXE	18			f	f	f	\N
\\xb488fa04ae7db2eaa84357e05dfd0a92fe71097f	Fox Nigga	FOXNIGA	18			f	f	f	\N
\\xb4ceed12d42c54431fe71362ca33c7e6d21762bb	First Meme on Sonic	FIRST	18			f	f	f	\N
\\xb4f58eeabe36711d72e99f35cbf36210561522be	PHANIC	PHANIC	18			f	f	f	\N
\\xb560f85861efb846c2b32ddcad5251d15f753c40	Pixel Frog	PIXELFROG	18			f	f	f	\N
\\xb5a10bd15af95381d830f71e85328f2d1d823de7	SONIC PUB	SPUB	18			f	f	f	\N
\\xb5ad363f9dc25766eb9367bb4ba8d9b8ddd48319	FREE THE MEME	FTM	18			f	f	f	\N
\\xb5b1b5130dfc55fad436e57fce5d769bdfe33390	Jergens	Jgs	18			f	f	f	\N
\\xb5ffb8b1a6832de1ba6b0c484da8541d87987439	To The Tits!	TTT	18			f	f	f	\N
\\xb65ebf29a6e3ce624c960a3aad39282ed57fcdf7	Sonic Print	SPRINT	18			f	f	f	\N
\\xb6fc47417518613cc64ab354e3863ad64558d34b	CODY	CODY	18			f	f	f	\N
\\xb70df8c0efb1469a26c50d2ad002b4f5f8f8a0ae	Monkey King	MK	18			f	f	f	\N
\\xb827e91c5cd4d6aca2fc0cd93a07db61896af40b	Spectra Token	SPECTRA	18			f	f	f	\N
\\xb885e8b1e5722c1e6306c413c9c307b7e81a41b3	WOLF TOKEN	WOLF	18			f	f	f	\N
\\xb895e3dbfb37a4cc6b4fb50b1cf903608e942ff9	Fee + Staked ALP	fsALP	18			f	f	f	\N
\\xb8b95a1929adf5f03ea766bbbd95150bed7d16fd	RABBY	RABBY	18			f	f	f	\N
\\xb8d485920e70e00719e557f769a2ff5e9527be02	Miles Tails Prower	TAILS	18			f	f	f	\N
\\xb8d5fdfc0efd09950fd9675cb62b54bc6d251594	THUNDER	THUNDER	18			f	f	f	\N
\\xb9995b174355f5d47d102673dad68ca848ff3656	Book OF Sonic	BOOS	18			f	f	f	\N
\\xb9a242f45b356b44298f310c491738350468c90c	lowkey	lowkey	18			f	f	f	\N
\\xb9e14f33366236b7afaa743353de3a1bae1c6d86	AIVeronica	AIV	8			f	f	f	\N
\\xba29c67f644ebbac3ea914f84c11751d28c69801	Claim your 400 Sonic reward	Claim at: mysonic.free.nf	18			f	f	f	\N
\\xba9dade8be86f84288be95879f59c827b4167c08	ARENA	ARENA	18			f	f	f	\N
\\xbaabe86cd0fc43333398b12c0a68ebb93c769422	Kenzo	Ken	18			f	f	f	\N
\\xbabe3a232a667a8d14bc2835b003eb6a915c62fb	Ring	Ring	18			f	f	f	\N
\\xbb30e76d9bb2cc9631f7fc5eb8e87b5aff32bfbd	Sonic BTC	scBTC	8			f	f	f	\N
\\xbbe694fa9078c57a8df2b5b4166e859497d7e3e3	WTF Opossum	WTFO	18			f	f	f	\N
\\xbbf85620e7c8aeef1140c5e650c835e8e3caadb1	Marinir	Mir	18			f	f	f	\N
\\xbc0d0650412ef353d672c0bbd12efff90591b251	FutureStarter	FS	18			f	f	f	\N
\\xbc11ae5c44aac4c01ac3812fabc9bad7aa236806	Monkey Son	SON	18			f	f	f	\N
\\xbc1eaf18e6c99a3290577c3a994158fcd4a34f2f	Cyber Sonic Token 	SUSD.c	18			f	f	f	\N
\\xbc3a9ccc90a6f2491b571350e49542bdd4d9db1b	LOOL	LOL	18			f	f	f	\N
\\xbc5d753e9731aab01b69bb198041d3380cfb8cbd	Nigga	NIGGA	18			f	f	f	\N
\\xbcd495c83da204445306f5a5c1bac43b398a1779	patrix bag	PATRIX	18			f	f	f	\N
\\xbd13ce5afc0fa246e1d7cb108526cf732236d1fe	Fort Kekius	FKEK	18			f	f	f	\N
\\xbd7b931cad721abfe32d767e23985427ad140a05	SHADOW MAN	SHADOWMAN	18			f	f	f	\N
\\xbd7e56d86fd69d9a67b3082ab74d4e4a4212403c	Jurassic Park	JURASSIC	18			f	f	f	\N
\\xbe422dd2f451348d5d0979d8ab25b4c6eaad1eb2	Familio	F	18			f	f	f	\N
\\xbe51551fefb869635b0064eb1cfcc747a2b72871	Just Nine Token	9	9			f	f	f	\N
\\xbee65e9af970ef637a84293d238db4528a53bb47	Solidex Monkey	SEX	18			f	f	f	\N
\\xbf5457366583ae1343ab697a12218eb071603e56	Eat it	EATIT	18			f	f	f	\N
\\xbf5899166ac476370b3117c9256b7fc45624f4ea	Gravity Finance	GFI	18			f	f	f	\N
\\xbf5a48ec4403eae4944f9494caa073dd56007dda	$DUMP	$DUMP	18			f	f	f	\N
\\xbfdd4ea5fbdfb5e797da47b648eeeb5580378fbd	Mubarak	MBR	18			f	f	f	\N
\\xc0325375d8c4a88f4e03ff293037a4262ded3343	sqMILES	sqMILES	18			f	f	f	\N
\\xc0328eb3425e1c4099092555c6df1b7809f003c0	SUUUUUP	SUUUUUP	18			f	f	f	\N
\\xc046dcb16592fbb3f9fa0c629b8d93090dd4cb76	PASSTHEJOINT	JOINT	18			f	f	f	\N
\\xc048c9047144d21b77379a7b576437602ac8a812	firstdex	first	18			f	f	f	\N
\\xc0da8629599b364eb0a8921a477fb80440a68bd4	Lumos	LUMOS	18			f	f	f	\N
\\xc17463eb10d16e6493aaa395f80b9423f9ae6b05	SLONIC	SLONIC	18			f	f	f	\N
\\xc1ac6d480966ced520eff0e9b081b8ec30548790	SANIC	SANIC	18			f	f	f	\N
\\xc1c728b5debef350076466111960668ce1eca654	ECKKO	ECKKO	18			f	f	f	\N
\\xc214be3d3663653650a4cba10d279ed06467cc41	Tokai 	Tki	18			f	f	f	\N
\\xc2727ff8e6006ab4d4c3274045b4365b45cf6836	TSTo	TST	18			f	f	f	\N
\\xc30a7bd02b048732a81293dc8dc86f0a70de3649	WEWAGMI	WEWAGMI	18			f	f	f	\N
\\xc317dd28dabd8fb2b51761cd547c0008cb4b329a	WIBE CAT	WIBE	18			f	f	f	\N
\\xc31e2ac1a6fd9f80aaaa36a36530e035d2be8ac4	YOSHI on SONIC	YOSHI	18			f	f	f	\N
\\xc3de44dd5d08e8e581a31f1219d87c579813a4fd	Sonic Wu	SWU	18			f	f	f	\N
\\xc3ff266387174b0506ccdbcea4fee74074762023	DOGO	DOGO	18			f	f	f	\N
\\xc417fe5b42be03224e16cc85d2a08d2fe6b8a5fb	VODO	VODO	18			f	f	f	\N
\\xc47324385144e28a369dfe672bcccf01d43250e1	CLIZA AI	CLIZA	18			f	f	f	\N
\\xc48c34fcb7328c443e735f3e7ac393c703b192ad	BeanieZombie	BZ	18			f	f	f	\N
\\xc4bc4bbd408969597b3886eb7d29b6a5d6b43f58	DogeCeo	DOGECEO	18			f	f	f	\N
\\xc5138b757aad88c4356dca4b04852cbaae8c443a	Sega	Sega	18			f	f	f	\N
\\xc516422ec73df24d6b329ce4f4ab8818760837eb	Beby bret	Bret	18			f	f	f	\N
\\xc518f630cfa5e9fe92ca65892707df2b66ba4816	Astronaut	ASTRO	18			f	f	f	\N
\\xc52a41b03d1e5c68e9873effd29fdf71799c5ea0	Color Red	RED	18			f	f	f	\N
\\xc545a7700e429b7c2a7b3909c06396c48df062ae	Red	Cool	18			f	f	f	\N
\\xc55e93c62874d8100dbd2dfe307edc1036ad5434	Moo BIFI	mooBIFI	18			f	f	f	\N
\\xc5ad1f0c585e56ff924ad2eb6bff7b8d36e61dc2	aglaMerkl	aglaMerkl	6			f	f	f	\N
\\xc5b25aa71f439b315fb39f2ed318f21a0acd5c56	PONZICO	PONZI	18			f	f	f	\N
\\xc5be9ed36cbb282a923aa160fa62b9372f035a5b	Staked + Bonus + Fee NAVI	sbfNAVI	18			f	f	f	\N
\\xc5df092f5e36c5a3509aadf49bca44bf76920418	Soulja Boy	SBOY	18			f	f	f	\N
\\xc63228ccf15854549d605ca6462c507b11165faf	Silver Hedgehog	SILVER	18			f	f	f	\N
\\xc64403ccaafb31bd73f657e51642aa0bd6870ab1	SONICPAN	SONICPAN	18			f	f	f	\N
\\xc681c5784ab6765408abfc2aa40360eedc425d8c	Panda 	Pan 	18			f	f	f	\N
\\xc6f2107bc28fa237a65e5cf3fe81b1494eba27f5	Bot chat	BCHT	18			f	f	f	\N
\\xc7513ccde2d0e5442d3b00d0f798b9187662d073	Underwater Gimp	GIMP	18			f	f	f	\N
\\xc75bd15682636dfe1f45366246350c8b7cd7cd54	Black Lizard	BLACK LIZARD	18			f	f	f	\N
\\xc792a475432b23cdfabcbc4c507f127d88543567	Pierre Gasly	GASLY	18			f	f	f	\N
\\xc7b8dd73bb2339db36d4af734791a6bc00d4553c	SONIC INTERN	INTERN	18			f	f	f	\N
\\xc7ff3398c2f974b599229f16dae2dfebf41e7dd9	Gay Sonic	GONIC	18			f	f	f	\N
\\xc817380a2c15c153efe15a8684f780df2be38c92	Shaduw	SHADUW	18			f	f	f	\N
\\xc8449e006c5cb61959168f273c3e17fb8d2cd75e	Rome	ROME	18			f	f	f	\N
\\xc8b24a0bbac4520d3d53203c0053f37261aa9532	Mr Big	MrBig	18			f	f	f	\N
\\xc9251b3a0b7b89c0f4d090c1a42f73da53872605	BOPCAT	BOPCAT	18			f	f	f	\N
\\xc93111f677e187dcc7caf0fa8be5b24343c13b8b	KANYE	YE	18			f	f	f	\N
\\xc93d866a99ace145662332b4d9d344c630013095	SLIMON SONIC	SLIMON 	18			f	f	f	\N
\\xc9554c538eabff912f7a47b48ad021a4373b1f43	TRUMP AI	TRUMP AI	18			f	f	f	\N
\\xc9569a3cb748cf9bc5c69ff2c22a2c0e1d5e999a	Dora	Blue 	18			f	f	f	\N
\\xc973d023c105e14cff90463575b66600b4d9a7ca	Samoyed Coin	SAMO	18			f	f	f	\N
\\xc97d74d05eff009027bee8514c310a0b1e2d1c3c	Tribe	TRIBE	18			f	f	f	\N
\\xc9baa5f9f6f91f2323ae64721db1f627ea879d40	Panda 	Pan	18			f	f	f	\N
\\xc9eeab2d30b42610fbd366aee09937e3a68d7724	DARK SHADOW	Dark Shadow	18			f	f	f	\N
\\xc9f4f04a22628882843a0d7c736c2657b38c2bd5	SONICPAN	SONICPAN	18			f	f	f	\N
\\xca017cacd3bacb37c908b004d14d253f3e1f6775	DeepBook	DEEP	6			f	f	f	\N
\\xca20ac58282bb8c54b9c3f3b65bec7b893e34a5a	Sigma	SIGMA	18			f	f	f	\N
\\xca65ae14933604264214583ce4eb1d65c45bb9f8	satanic	satanic	18			f	f	f	\N
\\xca8cad1bf989f65d7836a0d3eba5e75677fd5f37	DOGGY	DOGGY	18			f	f	f	\N
\\xcb98f14c0d6dc8bde27d7812d189b8cee9ef25a5	Skyrocket	SKYROCKET	18			f	f	f	\N
\\xcbfe13919530cb054b9cabbf9cda1dd1d811e3e6	Coal	COAL	18			f	f	f	\N
\\xcc2ca3e423d9b4448fb01ffc4fa3be78d0fadfff	Sonic Money Glitch	SMG	18			f	f	f	\N
\\xcc835d13543cec819ac0226dd9ff35b6312b8fca	Eliteness.Network/eliteUSD	eliteUSD	18			f	f	f	\N
\\xccc0caf77d5441ed810b2a99dfa2d9c29dcc7c85	Pallet Global	PALLET	18			f	f	f	\N
\\xcd2d21b4449346984bf7a3fd7b2d2d2fe3d78e37	Vested NAVI	vNAVI	18			f	f	f	\N
\\xcd64624b4a60fb847421c9d5d51dec68c83a8808	Panda 	Nda 	18			f	f	f	\N
\\xcdeecef3ecc2d706c95525402c767ffaf745f78f	Sonichu	Sonichu	18			f	f	f	\N
\\xcdf35c0df020134b125c3b2a2ee18600c2ddde0f	Ghib May	LaMay	18			f	f	f	\N
\\xce4dd0aa20fab61cc1894606a9f36c576c01b9b5	Cobra Share	GCOBRA	18			f	f	f	\N
\\xce5b2f75e162773ed8fa00f709395ff344962e54	superme	super	18			f	f	f	\N
\\xcef2c44593e8164b7e3a97a036f34408b22538bf	Hachi Inu	HACHI INU	8			f	f	f	\N
\\xcf3fe6edfee9c7fdf7d53dc58f4efe66fe110981	Sonic Bunny	BUNNY	18			f	f	f	\N
\\xcf79fa2403418ee9ae4b7980e64b7f97517d06b4	Fee NSLP	fNSLP	18			f	f	f	\N
\\xcfa01d6b3b2d669ace1176fe5d8876c9b60276db	WAGMI	WAGMI	18			f	f	f	\N
\\xcfae6e44e44dffd0179a942046ac8869c2eb43a4	Mikul Koong	MIKUL	18			f	f	f	\N
\\xcfbd47cb6135402c95b0d1c4bc41d7da4cfe7601	Rocksonic	ROCK	18			f	f	f	\N
\\xcffa8b5ac78c0feadfea3f9eb9ac70eb7cf4b9f3	Rouge the Bat	BAT	18			f	f	f	\N
\\xd0045ce93aa3b50dcb2f9c3de8181e97ee8a9570	ONLY SONIC	ONLYSONIC	18			f	f	f	\N
\\xd0716ff760850d7f279cc562f421ffbb0f90ab66	Sonic AI	SONICAI	18			f	f	f	\N
\\xd0b18cbdea384b7db4c208962dad77365007fc6d	Tok the Dog	TOK	18			f	f	f	\N
\\xd1431e1055487e9e6112d8100565620fe8c9b3ae	REDDO	REDDO	18			f	f	f	\N
\\xd14ad10e83c2b60fa7fe73da640953fa7b891449	Robbot Crab	BOTCRAB	18			f	f	f	\N
\\xd15b5ad097209ed64b00f00f9f5b84321cc9ee90	Grok4	Grok4	18			f	f	f	\N
\\xd175bfac329df32c90092413270a768a6e7cf20e	KORKO	KORKO	18			f	f	f	\N
\\xd1baf14076446632d00edf3087d7fccfd84e8162	Smol sonic 	SON	18			f	f	f	\N
\\xd1f4414c66e5e046635a179143820f4cbf0d3d3b	Color Green	GREEN	18			f	f	f	\N
\\xd1feefcb68453ce835916ec9804901eed506ccbc	Dobujack	Djk	18			f	f	f	\N
\\xd259c1ae13e4acd745556913d044f08542418875	Moth	Moth	18			f	f	f	\N
\\xd2ab21879e805be99c0cec6e3a7516d32698ab29	Sonic Street Memes	SSM	18			f	f	f	\N
\\xd30c7966ed499bad02b14a1d2c6d43cb56ef6369	Staked GS LP	sGSlp	18			f	f	f	\N
\\xd38d04a882abb404457ba2b5af31c4b0deabebe0	SNOOP CAT	SNOOPCAT	18			f	f	f	\N
\\xd3c74cafc3c9c259062108dd1c3e5f8cf6a9fbdf	nonanmed	nonamed	18			f	f	f	\N
\\xd3dce716f3ef535c5ff8d041c1a41c3bd89b97ae	Sonic USD	scUSD	6			f	t	f	\N
\\xd43b5d6899635e514a00b475eea04c364979e076	Free Money Market	fBUX	18			f	f	f	\N
\\xd441a37aa73fc1ddd2db99fc4c92f233b7d41cbd	Hubble Protocol Shares	HUBBLE	18			f	f	f	\N
\\xd48e7eef5e1ee394a1308f1c9b0ad219f3dd879b	Murkel	MRL	18			f	f	f	\N
\\xd4a5c68a1ed1fc2bb06cba2d90d6adeee7503671	HOOPS the Squirrel	HOOPS	18			f	f	f	\N
\\xd4aa386bfceeedd9de0875b3ba07f51808592e22	Eliteness.Network/eliteRingsScUSD	eliteRingsScUSD	6			f	f	f	\N
\\xd4f98b14d92b8c8755cbecddfc25baf17fcb34e3	Pumpkin Launch	PUNCH	18			f	f	f	\N
\\xd54fbdcf4f07be34b9a7f36f8b9f2b83274e6982	HEDGY the hedgehog	HEDGY	18			f	f	f	\N
\\xd6259e23e9c4ac3b161355abf7d9846ea2a376b3	Sonic BRUH	$BRUH	18			f	f	f	\N
\\xd6c409962e65c03a1e823149ff89448ecea120b1	SAKURA	SAKURA	18			f	f	f	\N
\\xd70c020c48403295100884ee47db80d51baa9d87	Beefy Gems Season 1	beGEMS1	18			f	f	f	\N
\\xd7113ed11ecb6ae8cf7340ff73807a44abdf5447	ELON	ELON	18			f	f	f	\N
\\xd73e4023b931c236339befa845fe562902e20def	Betti	Bet	18			f	f	f	\N
\\xd7beeb52fbeb569dcacba83bb396f6b360d15551	Degen Cat	DEGEN	18			f	f	f	\N
\\xd7f7161b008a798ce01fed14fa7479ebb7a34f9f	ANDRe	ANDR	18			f	f	f	\N
\\xd81345187c8e2a24419996d0fea18ac60464ceb2	Blue Pepe	BPEPE	18			f	f	f	\N
\\xd8794eee1bc5a883d42c737e653a237adb6acdcc	Shiba Sonic	SHIBA	18			f	f	f	\N
\\xd900bfe4a052d281b64018863e7ce5274e491efa	DIAMOND FOX	DIAMONDFOX	18			f	f	f	\N
\\xd91e7c0570dd5dbc8b49286f2c0bac9fe576a1b8	FOX SONIC	FOXSONIC	18			f	f	f	\N
\\xd98727a8e8ee57e284a6854c2f9a140fe2d1b752	Coconuts	COCONUTS	18			f	f	f	\N
\\xd9b37645ef67ecee1ad708f019e5c001378b1c0d	Artifical Intelligence	AI	18			f	f	f	\N
\\xd9b5bbb21a96eb436cafc57ed40978c6cecca7b8	Lock coin	LOCK	18			f	f	f	\N
\\xda042c6ec05c3656c1ee4d31f5034685dcbc4425	Ugly Sonic	UGLY	18			f	f	f	\N
\\xda4e53fa1369282b9b6ccbbc4cc513f53eca2e5c	World Coin	WORLD	18			f	f	f	\N
\\xdae675402b8e0e64d1a008509f5ba7372e642b77	Abracadabraclassic	Spell	18			f	f	f	\N
\\xdb32789cd7f732eefbfbc6b4f02322669452acca	Jayen	Jay	18			f	f	f	\N
\\xdb6e5dc4c6748ececb97b565f6c074f24384fd07	Moo SiloV2 Sonic USDC.e (wS Market)	mooSiloV2SonicUSDC.e (wS Market)	18			f	f	f	\N
\\xdb962e5e24beb9693ac048213034e0582b7397f3	Criket	CRIKET	18			f	f	f	\N
\\xdbb61d3e5da861c4b216f034a4cb7c1ec8a00038	kanyewifsonichat	kanye	18			f	f	f	\N
\\xdbcf51eb706fb4d223f0166ee83d3f544619d13b	Owl	OWL	18			f	f	f	\N
\\xdbde38013d44ae23badc4cd8081271b8028ecaf4	Equalizer Diamonds	DIAMONDS	9			f	f	f	\N
\\xdbf658cbfe9c3e7f6ad6961bf64e2688a3419942	Community is key	KEY	18			f	f	f	\N
\\xdbfeac9bfa86c8360e385e8b56f10fe647521eab	SANIC	SANIC	18			f	f	f	\N
\\xdc7e7be4b110eff1cc1433f220d14d07d26d034d	SUPER CAT	SUPERCAT	18			f	f	f	\N
\\xdd5151e69a45deb4b586151eea44fb0d1110aec3	TEST 1	TST1	18			f	f	f	\N
\\xddf26b42c1d903de8962d3f79a74a501420d5f19	Equalizer on Sonic	EQUAL	18			f	t	f	\N
\\xde55b113a27cc0c5893caa6ee1c020b6b46650c0	DEUS	DEUS	18			f	f	f	\N
\\xde67eaf28dc214fd213eddf9c9d731c20ce51dd2	YAOKING	$YAO	18			f	f	f	\N
\\xded6aae29fb48dc77e90030e25ab8d5e74514426	Sonic Billy	sBilly	18			f	f	f	\N
\\xdf01dfffb7dbc22b2478e5f5df9e020c73976d4d	Raxzer	RTK	18			f	f	f	\N
\\xdf456c5137c562f7ba7ace9364198e80d6553ac3	Fee + Staked NLP	fsNLP	18			f	f	f	\N
\\xdfc012a1ac1418ea031ca3b8f9f581a8305180ff	Dragon Sonic	DRANIC	18			f	f	f	\N
\\xe104176d1ebe5552315ada98d7b2c7ab5320d085	Lol Happy Field	LHF	18			f	f	f	\N
\\xe13de1217939a6a7a2f93732685af892c84e2a7a	AI Interface	AII	18			f	f	f	\N
\\xe1da92b61fb9a41aef616c5f36ab588b50062b12	ENGLAND	ENGLAND	18			f	f	f	\N
\\xe21c9a93f7dae8f5785062509ded85b66d198c87	PUMP	PUMP	18			f	f	f	\N
\\xe2274e87bc8f253ef886d57ea7f1b35535264e95	YOGA ARMY	YGA	18			f	f	f	\N
\\xe25d7abe597884c137ccb9306d378664a3011a87	Super Sonjec	SONJEC	18			f	f	f	\N
\\xe2b404e97d203c3f889e6fced72831ec06e7e9ef	JOBS	JOBS	18			f	f	f	\N
\\xe2dbfb3500c93c9cfeef18db314209df57c35075	party mon	PARTY	18			f	f	f	\N
\\xe3219b2574748e6632ffbf4e4d85bab9997d85e5	Live Stream	LIVE	18			f	f	f	\N
\\xe32f5f59102b3036d68c405305de89c168820219	VECTOR	VECTOR	18			f	f	f	\N
\\xe3b039056b6780d595a1395ae578ef52df657b56	Sonic Wojak	SONJAK	18			f	f	f	\N
\\xe402956c0883728afe342133fa643b47910a3d4c	Bad Boy	BBOY	18			f	f	f	\N
\\xe41c6ab19f9a3490b155f70bfeed8b110b69093f	Anita AI	ANITA	8			f	f	f	\N
\\xe4a4353cd8f008f1a70f1a564535990479e8ceb7	Paladin Token	PAL	18			f	f	f	\N
\\xe4b7be17b0f44f52094f664b482f1f892e771fdd	Cat Gang	CatGang	18			f	f	f	\N
\\xe51ee9868c1f0d6cd968a8b8c8376dc2991bfe44	PaintSwap	BRUSH	18			f	t	f	\N
\\xe53afa646d48e9ef68fcd559f2a598880a3f1370	PLUS	PLUS	18			f	f	f	\N
\\xe569821a7b621cc16c447c19297089b7205a6d30	Poor 	POOR	18			f	f	f	\N
\\xe5b8a774600b5d68f04f5d2145159165d14874ad	DeepSeek AI (deepseekaibnb.com)	DEEPSEEK	8			f	f	f	\N
\\xe5cc6237ccb3dcbbed0918543911d734d1dce528	Jergens	Jgs 	18			f	f	f	\N
\\xe5da20f15420ad15de0fa650600afc998bbe3955	Beets Staked Sonic	stS	18			f	t	f	\N
\\xe5f1520f2cabf8e7e1f35891bdf3b0a766b24714	sogmi	sw	18			f	f	f	\N
\\xe6cc4d855b4fd4a9d02f46b9adae4c5efb1764b5	LUDWIG	LUDWIG	18			f	f	f	\N
\\xe6cdb8208115dc9a9352dc2bff46515ae5d29dbf	Mickey 	Mouse	18			f	f	f	\N
\\xe70c409822e860c439c1767c1019c067a7208a78	Foxxy	FOX	18			f	f	f	\N
\\xe715cba7b5ccb33790cebff1436809d36cb17e57	Bridged EURC (Sonic Labs)	EURC.e	6			f	f	f	\N
\\xe765c9b3c2aedd334f90e315080307f3c8432fa4	Sonicbonk	SOBO	18			f	f	f	\N
\\xe7ce13dffa8fcdef98dbc5eab83f1da8235b7e1a	pandi	PANDII	18			f	f	f	\N
\\xe8143c8ebef6fc6f0bfedf7e50b360b13eb7b429	Rich Cat	RCAT	18			f	f	f	\N
\\xe8356dd5e45c5248aa4ea54d291c90f5b5de6c70	Toreto uno	Toreto 	18			f	f	f	\N
\\xe83fdad15827ec55d8a47e6f4479eb00422f9552	spongebob	SPONGE	18			f	f	f	\N
\\xe84a12199bb114f71c1bc47e8d9b16da774fec69	Speed Demon	Speed Demon	18			f	f	f	\N
\\xe8a00008369866c2ace7b481c6e7ca34714d3248	Polter Variable Debt pUSDC.e	variableDebtpUSDC.e	6			f	f	f	\N
\\xe920d1da9a4d59126dc35996ea242d60efca1304	Derp Token	DERP	18			f	t	f	\N
\\xe96959ead7acbb50f1357ef16710c0bd6b2fe74e	Sheela 	Eela	18			f	f	f	\N
\\xe9729973be69f1456e7babe6be8d2a4d289fcc26	RichSoon	RS	18			f	f	f	\N
\\xe9a15a354e259377b3909c13acfd0102b8f75545	MUBARAK	MUBARAK	18			f	f	f	\N
\\xea23c49c156ea501ce60151ad5febea52d5686b9	SonicSale Token	⚡	18			f	f	f	\N
\\xea2bac38485750791d049c0c918d49378a3b3194	Fire Sonic	FIRE	18			f	f	f	\N
\\xeaa74d7f42267eb907092af4bc700f667eed0b8b	Aave Sonic stS	aSonstS	18			f	f	f	\N
\\xeb396d2f1f3b587e7adb2f9213da05535cb723e9	Queen Cleopatra	Cleopatra	18			f	f	f	\N
\\xeb7046638f667935235fad2b8f579d54f6a1edb6	Poppy 	Pop	18			f	f	f	\N
\\xeba86d8b84ed569ec63db14012566e2949848495	GIGA 	GIGA	18			f	f	f	\N
\\xebfdfb6749cb77715f05b15a3a8605b52d73e2ad	STARFOX	STARFOX	18			f	f	f	\N
\\xec83c74dce7d44e369b5f042c0f74da61e5325e6	Colourfull	COLOURFULL	18			f	f	f	\N
\\xecf833d41ec9bcf25cabfa4204422ab34b9ba8cb	SONIC FUN	FUN	9			f	f	f	\N
\\xecfa44773461ac0f7006d0766605c6d0d0f9c82a	Sell and you lose	SellforL	18			f	f	f	\N
\\xed4142ae5548673f9ef4ce8a6d7cfc9a0b99fb60	Old Money	OLDMONEY	18			f	f	f	\N
\\xed5740209fcf6974d6f3a5f11e295b5e468ac27c	KEWL EXCHANGE	KWL	18			f	f	f	\N
\\xed66ba9ee33507654017ace7fd407a4d3d4024c7	ANDRENOCRONJE	ADRCJ	18			f	f	f	\N
\\xedb3e3573ff0869a5cd599238222565959bc5693	Shark	Shark	18			f	f	f	\N
\\xedcc8d923aa1ee2dd1d9f11008342e47b9369bfa	Book Of Sonic	BOOS	18			f	f	f	\N
\\xeddd0d6757b8095f82172e9cdcd33147a1d4bea1	FREAKS	FREAKS	18			f	f	f	\N
\\xedf8b632b537d5993adb5e2e15882cd791c284cb	Fantom Bomb	fBOMB	18			f	f	f	\N
\\xee507bbfaffc1dbcb6d67c027c830ffa3d4d9660	drunk	DRUNK	18			f	f	f	\N
\\xee5e857e10e54c89b86feb0a18d291c0e1aab17a	Ski Mask Tang Cat	sktang	18			f	f	f	\N
\\xee6e55d96545b361d9b9938f2781f2c70369c238	Shiba $Wing	WING	8			f	f	f	\N
\\xee7a9a2422b8145b6da29931f4401d9d3fd3e5de	Generational Shit	FATSHIT	18			f	f	f	\N
\\xef8770e9506a8d1aae3d599327a39cf14b6b3dc4	Staked NAVI	sNAVI	18			f	f	f	\N
\\xefc165fdd4c3179ac98c1a274adf9076a1ebc85d	Pitbul	Bul	18			f	f	f	\N
\\xefcc8922613a40ad2a61c608ad395fbf41c142c3	Attack	ATTACK	18			f	f	f	\N
\\xf02b3b6de7a3f1ed2651e34812ea10c9850caf19	sQuoll Token	sQUO	18			f	f	f	\N
\\xf03fa1c72ae83e22297321f5d34ae47825af8bee	DumbAss	$DUMB	18			f	f	f	\N
\\xf05e9446cfc12bad565a94a409fed13fa3d3a2f1	Sonic Elon	SOLON	18			f	f	f	\N
\\xf07979c056b08ca1cf30fe1829bdf644003aa610	BALL NUTS	BALL	18			f	f	f	\N
\\xf0bf995f4c003cd4fe0bd3f790766968323e99c8	Dr. Eggman	ROBOTNIK	18			f	f	f	\N
\\xf1c9b8171bf3902554e791010ccbcd6bacba6efd	BEARZWIFGUNZ180042069	180042069	18			f	f	f	\N
\\xf1d06a43ec169814582c1c03ae05048a96662dfa	SuperSonic	SS	18			f	f	f	\N
\\xf1ef7d2d4c0c881cd634481e0586ed5d2871a74b	Pendle	PENDLE	18			f	t	f	\N
\\xf266aa0c5e6b387ac8f6cb42358ad8e138384f76	Bronk	BRONK	18			f	f	f	\N
\\xf26b3fd147619df61d4c1d0a9f7200b31a73fafa	Missor	Missor	18			f	f	f	\N
\\xf26ff70573ddc8a90bd7865af8d7d70b8ff019bc	Eggs	EGGS	18			f	t	f	\N
\\xf2968631d02330dc5e420373f083b7b4f8b24e17	Relic	RELIC	18			f	f	f	\N
\\xf29778f3a672ce0ae16b6b37c892cee5b33fd19c	DOSONIC	DOSO	18			f	f	f	\N
\\xf2a19617656a0382ad55ee1d3f5a2d209e691e7a	BOREDniga	BORED	18			f	f	f	\N
\\xf2d1c3d31f0333d9233a1cde7e0a650d54aa089b	Honey Is Money	HIM	18			f	f	f	\N
\\xf306d6d068283ce0a4c24549b59dfd310ed216bc	PIERRE GASLY	GASLY	18			f	f	f	\N
\\xf316a1cb7376021ad52705c1403df86c7a7a18d0	Vortex AI	VORTEX	18			f	f	f	\N
\\xf3d911f81c4a630e755b42c90942e278019709a7	Fee ALP	fALP	18			f	f	f	\N
\\xf4af13ad4d436294107b307360bb8a6a40d83760	CABRON	CABRON	18			f	f	f	\N
\\xf4f9c50455c698834bb645089dbaa89093b93838	toona	toona	18			f	t	f	\N
\\xf5b52fdec95c90de2e073a987888d53489fab9ad	Mubarak	MUBARAK	18			f	f	f	\N
\\xf6a884c3433293625e71845bd225bb7320adb928	CHADONIC	CHADO	18			f	f	f	\N
\\xf6de79b3c51cf8b792deb4666e5777398ad61c4e	Silver	SILVER	18			f	f	f	\N
\\xf6f62bdcd16b43070a0f37e5467d2c2d04e7212f	SONAPU	SONAPU	18			f	f	f	\N
\\xf6fe18c88b1fe713aae3684f9459041845274271	Mr.Peace	MR.PEACE	18			f	f	f	\N
\\xf724ed031c56c7b9def9060a78e1f7d228bfe71c	WAIFU	WAIFU	18			f	f	f	\N
\\xf74ebd62b462dc6a83465a3648287ceb5bff87b6	Major Frog	MAJOR	18			f	f	f	\N
\\xf75df1725d574968e47fb54502f12fbf773ecbf8	BABY MOUSE	BMOUSE	18			f	f	f	\N
\\xf79e5e33b5ba1378d55d9656fff2939c671463fa	SNOWBANK	SNOWBANK	18			f	f	f	\N
\\xf7c40b83d5d9c9986e865df0bf1de75582dadd16	Silver The Hedgehog	SILVER	18			f	f	f	\N
\\xf7e84193a6a7e30fe5a6513a56394004f74eb0df	PeRoad Sonic	PRS 	18			f	f	f	\N
\\xf81ceb2a8f23c3595361092cbac6919bed334e13	Test1	TEST	18			f	f	f	\N
\\xf84bb0f09e294d42e891c9d5c7039d5ef5c7ed21	FUCKCRONJE	FUCKCRONJE	18			f	f	f	\N
\\xf85aa66f020a1265c223821d271cd856e324b1c8	Twitch Sonic	Twitch 	18			f	f	f	\N
\\xf8ea11b8530d7f3f92ba8fdb7b5bec6ea106f9b4	Bilie	Eliza 	18			f	f	f	\N
\\xf97d438bc03ad0f75b83ce5714c9619880b305bc	FIERY	FIERY	18			f	f	f	\N
\\xf9e92f8b8977d0d8760d68f95f74450862d26d90	KORKO	KORKO	18			f	f	f	\N
\\xfab25c21df0b5a47f0c58ac1d1c87f499f2ffd54	Dogie	DOGIE	18			f	f	f	\N
\\xfc0dd337b92baa949bc5d25fd9a99cb3b6873204	Sacra Gem 1	SACRA_GEM_1	18			f	f	f	\N
\\xfc71033af1f4064c15e20a559c03446dc17fc376	Panda 	Pan 	18			f	f	f	\N
\\xfc861b7202a3a8f314f1866b7c6e486bc8cad73a	Finger Panda	FPANDA	18			f	f	f	\N
\\xfcb40309646b1a1215d36682ea3e442d11246d1b	Amy Rose	AMY	18			f	f	f	\N
\\xfcc91ae641ad06d06606c7e2a1e9ad7df2b42757	Nomad Finance	NOMD	18			f	f	f	\N
\\xfceabd3a5cddca1bd0be5971e7ce52b6c9ebbbf4	Women's	Women's	18			f	f	f	\N
\\xfd494bfacad9fb887cfa96bbaba50a08bb0a456e	Keyboard Cat	KEYCAT	18			f	f	f	\N
\\xfd549fb76a523b2d75bac0a7ed0a3a5ba978da78	DOGEINU AI	INU	18			f	f	f	\N
\\xfd8f980061cabdf3e734916cb3d20d6af30330ae	infinity ai agent	INFINITY	18			f	f	f	\N
\\xfdd615303020aa81384c82de27f2fdb54d6940d7	MEMDEX	MEMDEX100	18			f	f	f	\N
\\xfe16b811483a40a86ef8361d94f9bef4608ec992	Squirrel	Ardil	18			f	f	f	\N
\\xfe3fbc808592a169b34f1202cc37ce3b84aba374	Zerebro	ZEREBRO	6			f	f	f	\N
\\xfe626a8475fbfbc856fc19bd8af11b122923cb9f	SonicSoda	SODA	18			f	f	f	\N
\\xfeddf8317830af1548b562dcd17078436c55411a	TestTK	TTK	18			f	f	f	\N
\\xfef7b4d8dc84658bd1572e2e803f1d64f1a2002e	Duko Coin	DUKO	18			f	f	f	\N
\\xfefcf7d3e7ebf86e3e9889830ae8470e2293ee5e	Deliland Land Token	LAND	18			f	f	f	\N
\\xff04b418fa56da41a9b37fc85e6ad24829950425	Excuse Me	EXCUSE	18			f	f	f	\N
\\xffc05d77e021f12878644537398160a54e33b5e4	Candle Token	CANDLE	18			f	f	f	\N
\\xfffffff80e1291dbb712536eebc9c27ff274a78e	Coin	COIN	18			f	f	f	\N
\.

-- Upsert from staging into the real table
INSERT INTO tokens_token (address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price)
SELECT address, name, symbol, decimals, logo, logo_uri, events_bugged, trusted, spam, copy_price
FROM _tokens_staging
ON CONFLICT (address) DO UPDATE SET
    name          = EXCLUDED.name,
    symbol        = EXCLUDED.symbol,
    decimals      = EXCLUDED.decimals,
    logo          = EXCLUDED.logo,
    logo_uri      = EXCLUDED.logo_uri,
    events_bugged = EXCLUDED.events_bugged,
    trusted       = EXCLUDED.trusted,
    spam          = EXCLUDED.spam,
    copy_price    = EXCLUDED.copy_price;

DROP TABLE _tokens_staging;

COMMIT;
